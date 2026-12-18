use anyhow::{Context, Result, bail};
use eframe::egui;
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use windows::{
    Win32::{
        Foundation::ERROR_FILE_NOT_FOUND,
        Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
        System::{Com::CoTaskMemFree, Registry::*, SystemInformation::GetLocalTime},
        UI::{Input::KeyboardAndMouse::*, Shell::*},
    },
    core::{GUID, HSTRING, w},
};

static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Capture,
    Move,
    Pen,
    Line,
    Arrow,
    Rectangle,
    Highlighter,
    Text,
    Recognize,
    Copy,
    Save,
    Undo,
    Redo,
    SelectAll,
    Delete,
    CaptureScreen,
    Step,
}

impl Action {
    pub const ALL: [Self; 17] = [
        Self::Capture,
        Self::Move,
        Self::Pen,
        Self::Line,
        Self::Arrow,
        Self::Rectangle,
        Self::Highlighter,
        Self::Text,
        Self::Recognize,
        Self::Copy,
        Self::Save,
        Self::Undo,
        Self::Redo,
        Self::SelectAll,
        Self::Delete,
        Self::CaptureScreen,
        Self::Step,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Capture => "Снимок области",
            Self::CaptureScreen => "Весь экран (быстро)",
            Self::Move => "Перемещение",
            Self::Pen => "Карандаш",
            Self::Line => "Линия",
            Self::Arrow => "Стрелка",
            Self::Rectangle => "Прямоугольник",
            Self::Highlighter => "Маркер",
            Self::Text => "Текст",
            Self::Step => "Нумерация шагов",
            Self::Recognize => "Текст и QR (OCR)",
            Self::Copy => "Копировать результат",
            Self::Save => "Сохранить снимок",
            Self::Undo => "Отменить",
            Self::Redo => "Повторить",
            Self::SelectAll => "Выделить текст OCR",
            Self::Delete => "Удалить объект",
        }
    }

    pub fn default_binding(self) -> Hotkey {
        let (key, control) = match self {
            Self::Capture => (VK_F12.0, true),
            Self::CaptureScreen => (VK_F12.0, true),
            Self::Move => (b'V' as u16, false),
            Self::Pen => (b'P' as u16, false),
            Self::Line => (b'L' as u16, false),
            Self::Arrow => (b'A' as u16, false),
            Self::Rectangle => (b'R' as u16, false),
            Self::Highlighter => (b'H' as u16, false),
            Self::Text => (b'T' as u16, false),
            Self::Step => (b'N' as u16, false),
            Self::Recognize => (b'O' as u16, true),
            Self::Copy => (b'C' as u16, true),
            Self::Save => (b'S' as u16, true),
            Self::Undo => (b'Z' as u16, true),
            Self::Redo => (b'Y' as u16, true),
            Self::SelectAll => (b'A' as u16, true),
            Self::Delete => (VK_DELETE.0, false),
        };
        Hotkey {
            key,
            control,
            alt: false,
            shift: self == Self::CaptureScreen,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hotkey {
    pub key: u16,
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Hotkey {
    // The standard Windows hotkey control stores the key in the low byte and
    // HOTKEYF_SHIFT/CONTROL/ALT in the high byte. Extended-key flags are cosmetic.
    pub fn packed(self) -> u32 {
        self.key as u32
            | (((self.shift as u32) | ((self.control as u32) << 1) | ((self.alt as u32) << 2)) << 8)
            | if matches!(self.key, 0x21..=0x28 | 0x2d | 0x2e) {
                0x800
            } else {
                0
            }
    }

    pub fn unpack(value: u32) -> Self {
        Self {
            key: (value & 255) as u16,
            shift: value & 0x100 != 0,
            control: value & 0x200 != 0,
            alt: value & 0x400 != 0,
        }
    }

    pub fn modifiers(self) -> HOT_KEY_MODIFIERS {
        let mut modifiers = MOD_NOREPEAT;
        if self.control {
            modifiers |= MOD_CONTROL;
        }
        if self.alt {
            modifiers |= MOD_ALT;
        }
        if self.shift {
            modifiers |= MOD_SHIFT;
        }
        modifiers
    }

    pub fn label(self) -> String {
        let mut parts = Vec::new();
        if self.control {
            parts.push("Ctrl".to_owned());
        }
        if self.alt {
            parts.push("Alt".to_owned());
        }
        if self.shift {
            parts.push("Shift".to_owned());
        }
        let mut buffer = [0u16; 64];
        let scan = unsafe { MapVirtualKeyW(self.key as u32, MAPVK_VK_TO_VSC) };
        let extended = matches!(self.key, 0x21..=0x28 | 0x2d | 0x2e);
        let count = unsafe {
            GetKeyNameTextW(
                ((scan << 16) | ((extended as u32) << 24)) as i32,
                &mut buffer,
            )
        };
        parts.push(if count > 0 {
            String::from_utf16_lossy(&buffer[..count as usize])
        } else {
            format!("VK {}", self.key)
        });
        parts.join("+")
    }

    pub fn shortcut(self) -> Option<egui::KeyboardShortcut> {
        use egui::Key;
        let key = match self.key {
            0x30..=0x39 => [
                Key::Num0,
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
                Key::Num9,
            ][(self.key - 0x30) as usize],
            0x41..=0x5a => [
                Key::A,
                Key::B,
                Key::C,
                Key::D,
                Key::E,
                Key::F,
                Key::G,
                Key::H,
                Key::I,
                Key::J,
                Key::K,
                Key::L,
                Key::M,
                Key::N,
                Key::O,
                Key::P,
                Key::Q,
                Key::R,
                Key::S,
                Key::T,
                Key::U,
                Key::V,
                Key::W,
                Key::X,
                Key::Y,
                Key::Z,
            ][(self.key - 0x41) as usize],
            0x70..=0x87 => [
                Key::F1,
                Key::F2,
                Key::F3,
                Key::F4,
                Key::F5,
                Key::F6,
                Key::F7,
                Key::F8,
                Key::F9,
                Key::F10,
                Key::F11,
                Key::F12,
                Key::F13,
                Key::F14,
                Key::F15,
                Key::F16,
                Key::F17,
                Key::F18,
                Key::F19,
                Key::F20,
                Key::F21,
                Key::F22,
                Key::F23,
                Key::F24,
            ][(self.key - 0x70) as usize],
            0x08 => Key::Backspace,
            0x09 => Key::Tab,
            0x0d => Key::Enter,
            0x20 => Key::Space,
            0x21 => Key::PageUp,
            0x22 => Key::PageDown,
            0x23 => Key::End,
            0x24 => Key::Home,
            0x25 => Key::ArrowLeft,
            0x26 => Key::ArrowUp,
            0x27 => Key::ArrowRight,
            0x28 => Key::ArrowDown,
            0x2d => Key::Insert,
            0x2e => Key::Delete,
            _ => return None,
        };
        Some(egui::KeyboardShortcut::new(
            egui::Modifiers {
                ctrl: self.control,
                command: false,
                alt: self.alt,
                shift: self.shift,
                mac_cmd: false,
            },
            key,
        ))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub autostart: bool,
    pub save_directory: PathBuf,
    pub autosave: bool,
    pub autosave_when: AutosaveWhen,
    pub include_cursor: bool,
    pub notify_copy: bool,
    pub auto_update: bool,
    pub hotkeys: BTreeMap<Action, Hotkey>,
    pub palette_position: Option<[f32; 2]>,
    pub recording: crate::recording::Preferences,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutosaveWhen {
    #[default]
    Copy,
    Selection,
}

impl Default for Settings {
    fn default() -> Self {
        let pictures = known_folder(&FOLDERID_Pictures).unwrap_or_else(|_| {
            PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Pictures")
        });
        Self {
            autostart: true,
            save_directory: pictures.join("FastShot"),
            autosave: false,
            autosave_when: AutosaveWhen::Copy,
            include_cursor: false,
            notify_copy: true,
            auto_update: true,
            palette_position: None,
            recording: crate::recording::Preferences::default(),
            hotkeys: Action::ALL
                .into_iter()
                .map(|action| (action, action.default_binding()))
                .collect(),
        }
    }
}

fn known_folder(id: &GUID) -> Result<PathBuf> {
    let path = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)? };
    let result = unsafe { path.to_string() };
    unsafe {
        CoTaskMemFree(Some(path.0.cast()));
    }
    Ok(PathBuf::from(result?))
}

impl Settings {
    pub fn path() -> Result<PathBuf> {
        // Also allows verification to use an isolated
        // configuration without changing the user's normal preferences.
        let directory = match std::env::var_os("FASTSHOT_CONFIG_DIR") {
            Some(directory) => PathBuf::from(directory),
            None => known_folder(&FOLDERID_RoamingAppData)?.join("FastShot"),
        };
        Ok(directory.join("settings.json"))
    }

    pub fn load() -> Result<Self> {
        Self::load_from(&Self::path()?)
    }

    pub fn instance_key() -> Result<String> {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        Self::path()?.hash(&mut hash);
        Ok(format!("{:016x}", hash.finish()))
    }

    fn load_from(path: &Path) -> Result<Self> {
        match fs::read(path) {
            Ok(data) => {
                serde_json::from_slice(&data).context("Не удалось прочитать настройки FastShot")
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).context("Не удалось открыть настройки FastShot"),
        }
    }

    pub fn binding(&self, action: Action) -> Hotkey {
        self.hotkeys
            .get(&action)
            .copied()
            .unwrap_or_else(|| action.default_binding())
    }

    pub fn validate(&self) -> Result<()> {
        if !self.save_directory.is_absolute() {
            bail!("Укажите полный путь к папке сохранения скриншотов")
        }
        if self.save_directory.is_file() {
            bail!("Вместо папки выбран файл")
        }
        for (index, action) in Action::ALL.iter().enumerate() {
            let binding = self.binding(*action);
            if binding.key == 0 || binding.key == VK_ESCAPE.0 {
                bail!(
                    "Задайте сочетание для «{}». Esc используется для выхода.",
                    action.title()
                )
            }
            if !matches!(action, Action::Capture | Action::CaptureScreen)
                && binding.shortcut().is_none()
            {
                bail!(
                    "Клавиша для «{}» не поддерживается. Используйте букву, цифру, F1–F24 или клавишу навигации.",
                    action.title()
                )
            }
            if Action::ALL[..index]
                .iter()
                .any(|other| self.binding(*other) == binding)
            {
                bail!(
                    "Сочетание {} назначено нескольким действиям",
                    binding.label()
                )
            }
        }
        for action in [Action::Capture, Action::CaptureScreen] {
            let capture = self.binding(action);
            if !capture.control
                && !capture.alt
                && !matches!(capture.key, 0x70..=0x87 | 0x2c | 0x13 | 0x91)
            {
                bail!(
                    "Для «{}» используйте Ctrl/Alt, функциональную клавишу или Print Screen",
                    action.title()
                )
            }
        }
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::path()?)
    }

    fn save_to(&self, path: &Path) -> Result<()> {
        self.validate()?;
        let parent = path
            .parent()
            .context("Не удалось определить папку настроек")?;
        fs::create_dir_all(parent)?;
        let temporary = parent.join(format!(
            "settings-{}-{}.tmp",
            std::process::id(),
            NEXT_FILE.fetch_add(1, Ordering::Relaxed)
        ));
        let result = (|| -> Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            file.write_all(&serde_json::to_vec_pretty(self)?)?;
            file.sync_all()?;
            drop(file);
            unsafe {
                MoveFileExW(
                    &HSTRING::from(temporary.as_os_str()),
                    &HSTRING::from(path.as_os_str()),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                )?;
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result.context("Не удалось сохранить настройки FastShot")
    }
}

pub fn save_screenshot(image: &RgbaImage, directory: &Path) -> Result<PathBuf> {
    fs::create_dir_all(directory).context("Не удалось создать папку скриншотов")?;
    let time = unsafe { GetLocalTime() };
    let stem = format!(
        "FastShot-{:04}-{:02}-{:02}-{:02}{:02}{:02}-{:03}",
        time.wYear,
        time.wMonth,
        time.wDay,
        time.wHour,
        time.wMinute,
        time.wSecond,
        time.wMilliseconds
    );
    for suffix in 0..10000 {
        let path = directory.join(if suffix == 0 {
            format!("{stem}.png")
        } else {
            format!("{stem}-{suffix}.png")
        });
        let file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error).context("Не удалось сохранить скриншот"),
        };
        let mut writer = BufWriter::new(file);
        let result = image
            .write_to(&mut writer, image::ImageFormat::Png)
            .map_err(anyhow::Error::from)
            .and_then(|_| writer.flush().map_err(Into::into));
        drop(writer);
        if let Err(error) = result {
            let _ = fs::remove_file(&path);
            return Err(error).context("Не удалось записать PNG");
        }
        return Ok(path);
    }
    bail!("Не удалось подобрать свободное имя скриншота")
}

const RUN_KEY: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

pub fn startup_command() -> Result<Option<String>> {
    unsafe {
        let mut size = 0;
        let result = RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            w!("FastShot"),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        );
        if result == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        result.ok()?;
        let mut value = vec![0u16; (size as usize).div_ceil(2)];
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            w!("FastShot"),
            RRF_RT_REG_SZ,
            None,
            Some(value.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .ok()?;
        let end = value.iter().position(|v| *v == 0).unwrap_or(value.len());
        Ok(Some(String::from_utf16(&value[..end])?))
    }
}

pub fn set_startup_command(command: Option<&str>) -> Result<()> {
    unsafe {
        let mut key = HKEY::default();
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        )
        .ok()?;
        let result = if let Some(command) = command {
            let wide: Vec<u16> = command.encode_utf16().chain(Some(0)).collect();
            let bytes: Vec<u8> = wide.into_iter().flat_map(u16::to_le_bytes).collect();
            RegSetValueExW(key, w!("FastShot"), None, REG_SZ, Some(&bytes)).ok()
        } else {
            let result = RegDeleteValueW(key, w!("FastShot"));
            if result == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                result.ok()
            }
        };
        let _ = RegCloseKey(key);
        result.context("Не удалось изменить автозапуск FastShot")
    }
}

pub fn enable_startup(enabled: bool) -> Result<()> {
    let command = if enabled {
        let executable = crate::installation::launcher()?;
        let command = format!("\"{}\"", executable.display());
        if command.encode_utf16().count() > 260 {
            bail!("Путь к программе слишком длинный для автозапуска Windows");
        }
        Some(command)
    } else {
        None
    };
    set_startup_command(command.as_deref())
}

pub fn initialize_first_run(settings: &Settings) -> Result<()> {
    if Settings::path()?.try_exists()? {
        return Ok(());
    }
    let previous = startup_command()?;
    enable_startup(settings.autostart)?;
    if let Err(error) = settings.save() {
        set_startup_command(previous.as_deref())
            .context(format!("{error:#}. Не удалось восстановить автозапуск"))?;
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn updates_default_to_enabled_and_preserve_saved_opt_out() {
        assert!(Settings::default().auto_update);
        let previous: Settings = serde_json::from_str(r#"{"autostart":false}"#).unwrap();
        assert!(previous.auto_update);
        let opted_out: Settings = serde_json::from_str(r#"{"auto_update":false}"#).unwrap();
        assert!(!opted_out.auto_update);
        let roundtrip: Settings =
            serde_json::from_slice(&serde_json::to_vec(&opted_out).unwrap()).unwrap();
        assert!(!roundtrip.auto_update);
    }

    #[test]
    fn fixes_first_launch_defaults_to_autostart_without_overriding_saved_opt_out() {
        assert!(Settings::default().autostart);
        let directory = directory("autostart-default");
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("settings.json");
        fs::write(&path, br#"{"autostart":false}"#).unwrap();
        assert!(!Settings::load_from(&path).unwrap().autostart);
        fs::write(&path, b"{}").unwrap();
        assert!(Settings::load_from(&path).unwrap().autostart);
        fs::remove_dir_all(directory).unwrap();
    }

    pub(crate) fn directory(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "FastShot-test-{}-{}-{label}",
            std::process::id(),
            NEXT_FILE.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn preferences_roundtrip_replace_atomically_and_fill_missing_defaults() {
        let directory = directory("настройки");
        let path = directory.join("settings.json");
        let mut settings = Settings::load_from(&path).unwrap();
        settings.autosave = true;
        settings.save_directory = directory.join("снимки");
        settings.palette_position = Some([40.0, 75.0]);
        settings.include_cursor = true;
        settings.notify_copy = false;
        settings.recording.format = crate::recording::Format::Gif;
        settings.recording.system_audio = false;
        settings.recording.microphone_id = Some("selected-test-microphone".into());
        settings.recording.include_cursor = false;
        settings.recording.highlight_clicks = false;
        settings.hotkeys.insert(
            Action::CaptureScreen,
            Hotkey {
                key: b'Q' as u16,
                control: true,
                alt: true,
                shift: true,
            },
        );
        settings.hotkeys.insert(
            Action::Capture,
            Hotkey {
                key: b'Q' as u16,
                control: true,
                alt: true,
                shift: false,
            },
        );
        settings.save_to(&path).unwrap();
        settings.autosave = false;
        settings.save_to(&path).unwrap();
        let loaded = Settings::load_from(&path).unwrap();
        assert!(!loaded.autosave);
        assert_eq!(loaded.save_directory, settings.save_directory);
        assert_eq!(loaded.palette_position, settings.palette_position);
        assert!(loaded.include_cursor);
        assert!(!loaded.notify_copy);
        assert_eq!(loaded.recording.format, crate::recording::Format::Gif);
        assert!(!loaded.recording.system_audio);
        assert_eq!(
            loaded.recording.microphone_id.as_deref(),
            Some("selected-test-microphone")
        );
        assert!(!loaded.recording.include_cursor);
        assert!(!loaded.recording.highlight_clicks);
        assert_eq!(
            loaded.binding(Action::CaptureScreen),
            settings.binding(Action::CaptureScreen)
        );
        assert_eq!(
            loaded.binding(Action::Capture),
            settings.binding(Action::Capture)
        );
        fs::write(&path, br#"{"autosave":true}"#).unwrap();
        let loaded = Settings::load_from(&path).unwrap();
        assert!(loaded.autosave);
        assert_eq!(loaded.palette_position, None);
        assert!(!loaded.include_cursor);
        assert!(loaded.recording.highlight_clicks);
        assert!(loaded.notify_copy);
        assert_eq!(
            loaded.binding(Action::CaptureScreen),
            Action::CaptureScreen.default_binding()
        );
        assert_eq!(loaded.binding(Action::Copy), Action::Copy.default_binding());
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn invalid_and_duplicate_bindings_and_relative_folders_are_rejected() {
        let mut settings = Settings::default();
        settings.validate().unwrap();
        settings
            .hotkeys
            .insert(Action::Copy, settings.binding(Action::Save));
        assert!(settings.validate().is_err());
        settings
            .hotkeys
            .insert(Action::Copy, Action::Copy.default_binding());
        settings
            .hotkeys
            .insert(Action::Capture, Action::Pen.default_binding());
        assert!(settings.validate().is_err());
        settings
            .hotkeys
            .insert(Action::Capture, Action::Capture.default_binding());
        settings.save_directory = "relative".into();
        assert!(settings.validate().is_err());
    }

    #[test]
    fn quick_capture_requires_a_safe_global_binding_and_cannot_share_an_action() {
        let mut settings = Settings::default();
        settings
            .hotkeys
            .insert(Action::CaptureScreen, Action::Pen.default_binding());
        assert!(settings.validate().is_err());
        settings.hotkeys.insert(
            Action::CaptureScreen,
            Hotkey {
                key: b'Q' as u16,
                control: false,
                alt: false,
                shift: true,
            },
        );
        assert!(settings.validate().is_err());
        settings
            .hotkeys
            .insert(Action::CaptureScreen, settings.binding(Action::Capture));
        assert!(settings.validate().is_err());
        settings.hotkeys.insert(
            Action::CaptureScreen,
            Hotkey {
                key: VK_SNAPSHOT.0,
                control: true,
                alt: false,
                shift: true,
            },
        );
        settings.validate().unwrap();
        for action in Action::ALL {
            assert_eq!(
                Hotkey::unpack(settings.binding(action).packed()),
                settings.binding(action)
            );
        }
    }

    #[test]
    fn screenshot_names_are_unique_and_png_pixels_survive_unicode_paths() {
        let directory = directory("скриншоты");
        let image = RgbaImage::from_pixel(17, 13, image::Rgba([31, 87, 155, 255]));
        let mut paths = Vec::new();
        for _ in 0..6 {
            let path = save_screenshot(&image, &directory).unwrap();
            assert!(!paths.contains(&path));
            assert_eq!(image::open(&path).unwrap().to_rgba8(), image);
            paths.push(path);
        }
        fs::remove_dir_all(directory).unwrap();
    }
}
