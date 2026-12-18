use crate::{
    native,
    settings::{self, Action, AutosaveWhen, Hotkey, Settings},
    updates::{self, Manager},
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
const AUTO_UPDATE: usize = 40;
const CHECK_UPDATE: usize = 41;
const INSTALL_UPDATE: usize = 42;
const RELEASES: usize = 43;
const UPDATE_STATUS: usize = 44;
const RELEASE_NOTES: usize = 45;
const RELEASE_TITLE: usize = 46;
const HOTKEY_NOTICE: usize = 47;
const RECORD_SYSTEM: usize = 50;
const RECORD_MIC: usize = 51;
const RECORD_DEVICE: usize = 52;
const RECORD_REFRESH: usize = 53;
const RECORD_CURSOR: usize = 54;
const RECORD_FORMAT: usize = 55;
const RECORD_CLICKS: usize = 56;
const UPDATES_TIMER: usize = 0xf502;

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
    updater: Option<Manager>,
    updates_loaded: bool,
    update_display: String,
    hotkey_notice: String,
    microphones: Vec<crate::recording::Microphone>,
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
        for (index, title) in ["Основные", "Горячие клавиши", "Обновления", "Видео"]
            .iter()
            .enumerate()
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
        self.label("Папка сохранения снимков и видео", [30, 151, 600, 20], 0)?;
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
            (false, "Редактор", [24, 140, 642, 234], 162, 8),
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
        self.label(
            &format!("Установлена версия v{}", env!("CARGO_PKG_VERSION")),
            [30, 50, 610, 22],
            2,
        )?;
        self.add(
            w!("BUTTON"),
            "Скачивать обновления в фоне и устанавливать при следующем запуске",
            WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            AUTO_UPDATE,
            [30, 78, 625, 25],
            Some(2),
        )?;
        self.add(
            w!("STATIC"),
            "Нажмите «Проверить обновления»",
            WINDOW_STYLE(0),
            UPDATE_STATUS,
            [30, 112, 250, 70],
            Some(2),
        )?;
        for (id, title, y) in [
            (CHECK_UPDATE, "Проверить обновления", 190),
            (INSTALL_UPDATE, "Обновить и перезапустить сейчас", 228),
            (RELEASES, "Релизы на GitHub", 266),
        ] {
            self.add(
                w!("BUTTON"),
                title,
                WS_TABSTOP,
                id,
                [30, y, 250, 28],
                Some(2),
            )?;
        }
        self.add(
            w!("STATIC"),
            "Что нового",
            WINDOW_STYLE(0),
            RELEASE_TITLE,
            [300, 112, 355, 22],
            Some(2),
        )?;
        self.add(
            w!("EDIT"),
            "Описание изменений появится после проверки GitHub.",
            WS_TABSTOP
                | WS_BORDER
                | WS_VSCROLL
                | WINDOW_STYLE(ES_MULTILINE as u32 | ES_READONLY as u32 | ES_AUTOVSCROLL as u32),
            RELEASE_NOTES,
            [300, 138, 355, 166],
            Some(2),
        )?;
        self.label("Загрузка идёт в фоне. Обновление применяется при следующем запуске FastShot. Для установки сейчас нажмите кнопку перезапуска.", [30, 316, 625, 34], 2)?;
        for (id, title, y) in [
            (RECORD_SYSTEM, "Записывать системный звук", 58),
            (RECORD_MIC, "Записывать микрофон", 92),
            (RECORD_CURSOR, "Показывать курсор в видео", 212),
            (RECORD_CLICKS, "Подсвечивать нажатия мыши", 242),
        ] {
            self.add(
                w!("BUTTON"),
                title,
                WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
                id,
                [30, y, 610, 25],
                Some(3),
            )?;
        }
        self.label("Микрофон", [30, 135, 600, 22], 3)?;
        self.add(
            w!("COMBOBOX"),
            "",
            WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            RECORD_DEVICE,
            [30, 163, 515, 240],
            Some(3),
        )?;
        self.add(
            w!("BUTTON"),
            "Обновить",
            WS_TABSTOP,
            RECORD_REFRESH,
            [555, 163, 100, 26],
            Some(3),
        )?;
        self.label("Формат записи", [30, 280, 150, 22], 3)?;
        let format = self.add(
            w!("COMBOBOX"),
            "",
            WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            RECORD_FORMAT,
            [185, 277, 470, 120],
            Some(3),
        )?;
        for title in ["MP4 — видео со звуком", "GIF — анимация без звука"]
        {
            let title = HSTRING::from(title);
            unsafe {
                SendMessageW(
                    format,
                    CB_ADDSTRING,
                    None,
                    Some(LPARAM(title.as_ptr() as isize)),
                );
            }
        }
        self.label("Ореол в видео: левая кнопка — фиолетовый, правая — оранжевый, средняя — голубой. При удержании сжимается, после отпускания расходится и исчезает.", [30, 315, 620, 42], 3)?;
        self.refresh_microphones();
        self.add(
            w!("STATIC"),
            "",
            WINDOW_STYLE(0),
            HOTKEY_NOTICE,
            [12, 378, 666, 32],
            None,
        )?;
        self.button("По умолчанию", DEFAULTS, [12, 418, 136, 28])?;
        self.button("Сохранить", SAVE, [365, 418, 100, 28])?;
        self.button("Отмена", CANCEL, [473, 418, 95, 28])?;
        self.button("Применить", APPLY, [576, 418, 102, 28])?;
        self.status = self.add(
            w!("STATIC"),
            "",
            WINDOW_STYLE(0),
            0,
            [160, 421, 195, 22],
            None,
        )?;
        self.set_values();
        self.poll_updates();
        self.poll_hotkeys();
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
                (AUTO_UPDATE, self.settings.auto_update),
                (RECORD_SYSTEM, self.settings.recording.system_audio),
                (RECORD_MIC, self.settings.recording.microphone),
                (RECORD_CURSOR, self.settings.recording.include_cursor),
                (RECORD_CLICKS, self.settings.recording.highlight_clicks),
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
            let selected = self
                .settings
                .recording
                .microphone_id
                .as_ref()
                .and_then(|id| self.microphones.iter().position(|device| &device.id == id))
                .map(|index| index + 1)
                .unwrap_or(0);
            SendMessageW(
                self.control(RECORD_DEVICE),
                CB_SETCURSEL,
                Some(WPARAM(selected)),
                None,
            );
            SendMessageW(
                self.control(RECORD_FORMAT),
                CB_SETCURSEL,
                Some(WPARAM(usize::from(
                    self.settings.recording.format == crate::recording::Format::Gif,
                ))),
                None,
            );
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
            settings.auto_update =
                SendMessageW(self.control(AUTO_UPDATE), BM_GETCHECK, None, None).0 == 1;
            settings.recording.system_audio =
                SendMessageW(self.control(RECORD_SYSTEM), BM_GETCHECK, None, None).0 == 1;
            settings.recording.microphone =
                SendMessageW(self.control(RECORD_MIC), BM_GETCHECK, None, None).0 == 1;
            settings.recording.include_cursor =
                SendMessageW(self.control(RECORD_CURSOR), BM_GETCHECK, None, None).0 == 1;
            settings.recording.highlight_clicks =
                SendMessageW(self.control(RECORD_CLICKS), BM_GETCHECK, None, None).0 == 1;
            let selected = SendMessageW(self.control(RECORD_DEVICE), CB_GETCURSEL, None, None).0;
            settings.recording.microphone_id = if selected > 0 {
                self.microphones
                    .get(selected as usize - 1)
                    .map(|device| device.id.clone())
            } else {
                None
            };
            settings.recording.format =
                if SendMessageW(self.control(RECORD_FORMAT), CB_GETCURSEL, None, None).0 == 1 {
                    crate::recording::Format::Gif
                } else {
                    crate::recording::Format::Mp4
                };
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

    fn refresh_microphones(&mut self) {
        self.microphones = crate::recording::microphones().unwrap_or_default();
        if let Some(id) = &self.settings.recording.microphone_id
            && !self.microphones.iter().any(|device| &device.id == id)
        {
            self.microphones.push(crate::recording::Microphone {
                id: id.clone(),
                name: "Выбранный микрофон сейчас недоступен".into(),
            });
        }
        unsafe {
            let combo = self.control(RECORD_DEVICE);
            SendMessageW(combo, CB_RESETCONTENT, None, None);
            for name in std::iter::once("Микрофон по умолчанию в Windows")
                .chain(self.microphones.iter().map(|device| device.name.as_str()))
            {
                let name = HSTRING::from(name);
                SendMessageW(
                    combo,
                    CB_ADDSTRING,
                    None,
                    Some(LPARAM(name.as_ptr() as isize)),
                );
            }
            let selected = self
                .settings
                .recording
                .microphone_id
                .as_ref()
                .and_then(|id| self.microphones.iter().position(|device| &device.id == id))
                .map(|index| index + 1)
                .unwrap_or(0);
            SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(selected)), None);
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
            let restored_hotkey = native::restore_capture_hotkeys(&previous);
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
        self.arm_timer();
    }

    fn arm_timer(&self) {
        let mut delay = if self.page == 2 { 500 } else { 5000 };
        if let Some(updater) = &self.updater {
            delay = delay.min(
                updater
                    .poll_interval(self.settings.auto_update)
                    .as_millis()
                    .clamp(1, u32::MAX as u128) as u32,
            );
        }
        unsafe {
            SetTimer(Some(self.window), UPDATES_TIMER, delay, None);
        }
    }

    fn request_update(&mut self, install: bool) -> Result<()> {
        if install {
            // Preserve all pending preferences before an explicitly requested restart.
            self.apply()?;
        }
        if let Some(updater) = &mut self.updater {
            if install {
                updater.install();
            } else {
                updater.check(false);
            }
        } else if let Some(tray) = native::tray_window() {
            unsafe {
                PostMessageW(
                    Some(tray),
                    native::UPDATE_COMMAND,
                    WPARAM(if install { 2 } else { 1 }),
                    LPARAM(self.window.0 as isize),
                )?;
            }
        } else {
            self.updater = Manager::new()?;
            if let Some(updater) = &mut self.updater {
                if install {
                    updater.install();
                } else {
                    updater.check(false);
                }
            } else {
                anyhow::bail!("Дождитесь завершения другого обновления FastShot");
            }
        }
        self.poll_updates();
        self.arm_timer();
        Ok(())
    }

    fn poll_updates(&mut self) {
        if let Some(updater) = &mut self.updater {
            updater.tick(self.settings.auto_update);
            if updater.ready_for_manual_install(false) {
                match updater.launch_requested(true) {
                    Ok(()) => {
                        unsafe {
                            let _ = DestroyWindow(self.window);
                        }
                        return;
                    }
                    Err(error) => updater.fail(format!("{error:#}")),
                }
            }
        }
        let status = match &self.updater {
            Some(updater) => updater.status.clone(),
            None => match updates::Status::load() {
                Ok(status) => status,
                Err(_) => return,
            },
        };
        let display = serde_json::to_string(&status).unwrap_or_default();
        if display == self.update_display {
            return;
        }
        self.update_display = display;
        unsafe {
            let _ = SetWindowTextW(self.control(UPDATE_STATUS), &HSTRING::from(&status.message));
            let _ = EnableWindow(
                self.control(CHECK_UPDATE),
                status.installed && !status.busy(),
            );
            let _ = EnableWindow(
                self.control(INSTALL_UPDATE),
                status.installed
                    && (!status.busy() || status.phase == updates::Phase::Ready)
                    && status
                        .release
                        .as_ref()
                        .is_some_and(|release| release.is_newer()),
            );
            if let Some(release) = status.release {
                let _ = SetWindowTextW(
                    self.control(RELEASE_TITLE),
                    &HSTRING::from(format!("Что нового в {}", release.tag_name)),
                );
                let _ =
                    SetWindowTextW(self.control(RELEASE_NOTES), &HSTRING::from(release.notes()));
            } else {
                let _ = SetWindowTextW(
                    self.control(RELEASE_TITLE),
                    &HSTRING::from(format!("Что нового в v{}", env!("CARGO_PKG_VERSION"))),
                );
                let _ = SetWindowTextW(
                    self.control(RELEASE_NOTES),
                    &HSTRING::from(updates::installed_notes()),
                );
            }
        }
    }

    fn poll_hotkeys(&mut self) {
        let message = native::unavailable_capture_hotkeys().map(|missing| {
            let labels: Vec<_> = [Action::Capture, Action::CaptureScreen].into_iter()
                .zip(missing).filter(|(_, unavailable)| *unavailable).map(|(action, _)| self.settings.binding(action).label()).collect();
            if labels.is_empty() { String::new() }
            else { format!("Недоступные сочетания: {}. Захват работает через меню трея. Измените клавиши на вкладке «Горячие клавиши».", labels.join(", ")) }
        }).unwrap_or_default();
        if message != self.hotkey_notice {
            self.hotkey_notice = message;
            unsafe {
                let _ = SetWindowTextW(
                    self.control(HOTKEY_NOTICE),
                    &HSTRING::from(&self.hotkey_notice),
                );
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
            WM_TIMER if wp.0 == UPDATES_TIMER => {
                if state.page == 2 || state.updater.is_some() {
                    state.poll_updates();
                }
                state.poll_hotkeys();
                state.arm_timer();
                LRESULT(0)
            }
            native::UPDATE_EXIT => {
                let _ = DestroyWindow(window);
                LRESULT(0)
            }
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
                    RECORD_REFRESH => {
                        let previous = state.settings.clone();
                        state.settings = state.read_values();
                        state.refresh_microphones();
                        state.settings = previous;
                    }
                    CHECK_UPDATE | INSTALL_UPDATE => {
                        if let Err(error) = state.request_update(wp.0 & 0xffff == INSTALL_UPDATE) {
                            let _ = SetWindowTextW(
                                state.control(UPDATE_STATUS),
                                &HSTRING::from(format!("{error:#}")),
                            );
                        }
                    }
                    RELEASES => {
                        let _ = windows::Win32::UI::Shell::ShellExecuteW(
                            Some(window),
                            w!("open"),
                            &HSTRING::from(updates::RELEASES_URL),
                            None,
                            None,
                            SW_SHOWNORMAL,
                        );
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
                    if state.page == 2 && !state.updates_loaded {
                        state.updates_loaded = true;
                        let _ = state.request_update(false);
                    }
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
                let _ = KillTimer(Some(window), UPDATES_TIMER);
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
        if Settings::path()?.try_exists()? {
            settings.autostart = settings::startup_command()?.is_some();
        }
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
            updater: if native::tray_window().is_none() {
                Manager::new()?
            } else {
                None
            },
            updates_loaded: false,
            update_display: String::new(),
            hotkey_notice: String::new(),
            microphones: Vec::new(),
        });
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(None)?.into(),
            hIcon: native::application_icon(GetSystemMetrics(SM_CXICON))?,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            lpszClassName: w!("FastShotSettings"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut rect = RECT {
            right: state.scaled(690),
            bottom: state.scaled(460),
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
        state.arm_timer();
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
