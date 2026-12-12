use crate::{
    native,
    settings::{self, Action, Settings},
};
use anyhow::Result;
use std::{
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};
use velopack::locator::{LocationContext, VelopackLocator};
use windows::{
    Win32::{
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::Controls::*,
    },
    core::{HRESULT, HSTRING, PCWSTR, w},
};

static FIRST_RUN: AtomicBool = AtomicBool::new(false);
static RESTARTED: AtomicBool = AtomicBool::new(false);

pub fn locator() -> Result<VelopackLocator, velopack::Error> {
    velopack::locator::auto_locate_app_manifest(LocationContext::FromCurrentExe)
}

pub fn launcher() -> Result<PathBuf> {
    Ok(match locator() {
        Ok(locator) => locator
            .get_root_dir()
            .join(format!("{}.exe", locator.get_manifest_title())),
        Err(_) => std::env::current_exe()?,
    })
}

fn sync_startup() -> Result<()> {
    let settings = Settings::load()?;
    settings::initialize_first_run(&settings)?;
    settings::enable_startup(settings.autostart)
}

pub fn bootstrap() {
    // Captures and settings are separate processes. Only the tray may apply a pending update.
    velopack::VelopackApp::build()
        .set_auto_apply_on_startup(false)
        .on_first_run(|_| FIRST_RUN.store(true, Ordering::Relaxed))
        .on_restarted(|_| RESTARTED.store(true, Ordering::Relaxed))
        .on_after_install_fast_callback(|_| {
            if let Err(error) = sync_startup() {
                eprintln!("Не удалось включить автозапуск: {error:#}");
            }
        })
        .on_after_update_fast_callback(|_| {
            if let Err(error) = sync_startup() {
                eprintln!("Не удалось обновить автозапуск: {error:#}");
            }
        })
        .on_before_uninstall_fast_callback(|_| {
            // Remove only this installation's entry. Keep preferences and screenshots.
            if let Ok(launcher) = launcher()
                && settings::startup_command().ok().flatten().as_deref()
                    == Some(format!("\"{}\"", launcher.display()).as_str())
            {
                let _ = settings::enable_startup(false);
            }
        })
        .run();
}

pub fn restarted() -> bool {
    RESTARTED.load(Ordering::Relaxed)
}

pub fn tray_ready(previous_instance: bool) {
    if FIRST_RUN.swap(false, Ordering::Relaxed) {
        match std::env::current_exe().and_then(|exe| {
            let mut command = Command::new(exe);
            command.arg("--welcome");
            if previous_instance {
                command.arg("--previous-instance");
            }
            command.creation_flags(0x08000000).spawn()
        }) {
            Ok(child) => unsafe {
                let _ =
                    windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id());
            },
            Err(error) => native::show_error(&format!(
                "FastShot работает в трее. Не удалось открыть приветствие: {error}"
            )),
        }
    }
}

pub fn welcome() -> Result<()> {
    let previous_instance = std::env::args().any(|arg| arg == "--previous-instance");
    let settings = Settings::load()?;
    let conflicts = native::unavailable_capture_hotkeys().unwrap_or([false; 2]);
    let mut content = format!(
        "FastShot постоянно работает в фоне. Окно редактора открывается по горячей клавише.\n\n{} — выбрать область и сделать снимок\n{} — скопировать весь экран\n\nЗначок FastShot находится рядом с часами, иногда под стрелкой скрытых значков. Правой кнопкой по значку можно открыть настройки или выйти.\n\n{}",
        settings.binding(Action::Capture).label(),
        settings.binding(Action::CaptureScreen).label(),
        if settings.autostart {
            "Запуск вместе с Windows включён. Его можно отключить в настройках."
        } else {
            "Запуск вместе с Windows отключён в ваших настройках."
        }
    );
    if conflicts.into_iter().any(|conflict| conflict) {
        content.push_str("\n\nНекоторые горячие клавиши заняты другим приложением. Измените их в настройках; захват также доступен через меню значка.");
    }
    if previous_instance {
        content = "Уже работает другая копия FastShot. Завершите её через пункт «Выход» в меню значка рядом с часами, затем запустите установленный FastShot из меню «Пуск». Ваши настройки сохранены.\n\nПри следующем входе в Windows будет запускаться установленная версия, если автозапуск включён в настройках.".into();
    }
    let content = HSTRING::from(content);
    let mut buttons = vec![];
    if !previous_instance {
        buttons.push(TASKDIALOG_BUTTON {
            nButtonID: 100,
            pszButtonText: w!("Настройки"),
        });
    }
    buttons.push(TASKDIALOG_BUTTON {
        nButtonID: 101,
        pszButtonText: w!("Готово"),
    });
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_SIZE_TO_CONTENT | TDF_USE_HICON_MAIN,
        Anonymous1: TASKDIALOGCONFIG_0 {
            hMainIcon: native::application_icon(48)?,
        },
        pszWindowTitle: w!("FastShot — установка завершена"),
        pszMainInstruction: if previous_instance {
            w!("FastShot установлен. Завершите прежнюю копию")
        } else {
            w!("FastShot установлен и работает в фоне")
        },
        pszContent: PCWSTR(content.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: 101,
        pfCallback: Some(welcome_callback),
        cxWidth: 360,
        ..Default::default()
    };
    let mut button = 0;
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = TaskDialogIndirect(&config, Some(&mut button), None, None);
        CoUninitialize();
        result?;
    }
    if button == 100 {
        crate::settings_window::run()?;
    }
    Ok(())
}

unsafe extern "system" fn welcome_callback(
    window: windows::Win32::Foundation::HWND,
    notification: TASKDIALOG_NOTIFICATIONS,
    _: windows::Win32::Foundation::WPARAM,
    _: windows::Win32::Foundation::LPARAM,
    _: isize,
) -> HRESULT {
    if notification == TDN_CREATED {
        let _ = native::set_window_icons(window);
    }
    HRESULT(0)
}
