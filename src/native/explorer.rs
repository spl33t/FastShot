use anyhow::{Context, Result, bail};
use std::{
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::HWND,
        System::{
            Com::{
                CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize, IDispatch,
            },
            Variant::VARIANT,
        },
        UI::{
            Shell::{
                Folder2, IShellFolderViewDual, IShellWindows, IWebBrowserApp, SVSI_DESELECTOTHERS,
                SVSI_ENSUREVISIBLE, SVSI_FOCUSED, SVSI_SELECT, ShellExecuteW, ShellWindows,
            },
            WindowsAndMessaging::{
                GA_ROOT, GetAncestor, IsWindowVisible, SW_SHOWNORMAL, SetForegroundWindow,
            },
        },
    },
    core::{BSTR, HSTRING, Interface, w},
};

pub(super) fn reveal_file(path: &Path) {
    if !path.is_file() {
        return;
    }
    let path = path.to_owned();
    let _ = thread::Builder::new()
        .name("reveal-saved-file".to_owned())
        .spawn(move || {
            if let Err(error) = open_and_select(&path) {
                eprintln!("Не удалось выделить сохранённый файл: {error:#}");
            }
        });
}

pub(super) fn open_directory(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path).context("Не удалось создать папку сохранения")?;
    let path = path
        .canonicalize()
        .context("Не удалось найти папку сохранения")?;
    let parameters = HSTRING::from(format!("/n,\"{}\"", shell_path(&path).display()));
    let launched = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("explorer.exe"),
            &parameters,
            None,
            SW_SHOWNORMAL,
        )
    };
    if launched.0 as isize <= 32 {
        bail!("Проводник не запущен: {}", launched.0 as isize);
    }
    Ok(())
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

fn windows(shell: &IShellWindows) -> Result<Vec<(HWND, IWebBrowserApp)>> {
    let count = unsafe { shell.Count()? };
    Ok((0..count)
        .filter_map(|index| unsafe {
            let browser = shell
                .Item(&VARIANT::from(index))
                .ok()?
                .cast::<IWebBrowserApp>()
                .ok()?;
            let window = GetAncestor(HWND(browser.HWND().ok()?.0 as *mut _), GA_ROOT);
            Some((window, browser))
        })
        .collect())
}

fn shell_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix("\\\\?\\UNC\\") {
        PathBuf::from(format!("\\\\{rest}"))
    } else if let Some(rest) = text.strip_prefix("\\\\?\\") {
        PathBuf::from(rest)
    } else {
        path.to_owned()
    }
}

fn open_and_select(path: &Path) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    let _apartment = Apartment;
    let path = path.canonicalize()?;
    let parent = path.parent().context("У файла нет папки")?;
    let filename = path
        .file_name()
        .context("У файла нет имени")?
        .to_string_lossy();
    let shell: IShellWindows = unsafe { CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)? };
    let before: Vec<_> = windows(&shell)?
        .into_iter()
        .map(|(window, _)| window)
        .collect();
    let parameters = HSTRING::from(format!("/n,/select,\"{}\"", shell_path(&path).display()));
    let launched = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("explorer.exe"),
            &parameters,
            None,
            SW_SHOWNORMAL,
        )
    };
    if launched.0 as isize <= 32 {
        bail!("Проводник не запущен: {}", launched.0 as isize);
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        for (window, browser) in windows(&shell).unwrap_or_default() {
            if before.contains(&window) || !unsafe { IsWindowVisible(window).as_bool() } {
                continue;
            }
            let selected = (|| -> Result<bool> {
                unsafe {
                    let view = browser.Document()?.cast::<IShellFolderViewDual>()?;
                    let folder = view.Folder()?;
                    let actual = folder.cast::<Folder2>()?.Self_()?.Path()?.to_string();
                    if Path::new(&actual).canonicalize()?.as_path() != parent {
                        return Ok(false);
                    }
                    let item: IDispatch =
                        folder.ParseName(&BSTR::from(filename.as_ref()))?.cast()?;
                    let item = VARIANT::from(item);
                    let _ = SetForegroundWindow(window);
                    let flags = SVSI_SELECT.0
                        | SVSI_DESELECTOTHERS.0
                        | SVSI_ENSUREVISIBLE.0
                        | SVSI_FOCUSED.0;
                    view.SelectItem(&item, flags)?;
                    let focused = view.FocusedItem()?.Path()?.to_string();
                    Ok(Path::new(&focused).canonicalize()? == path
                        && view.SelectedItems()?.Count()? == 1)
                }
            })();
            if selected.unwrap_or(false) {
                return Ok(());
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    bail!("Новое окно Проводника не подтвердило выделение файла")
}
