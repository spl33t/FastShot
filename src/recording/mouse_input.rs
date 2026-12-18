use super::{
    Region,
    mouse_effects::{self, Button, Effects},
};
use anyhow::{Context, Result, bail};
use std::{
    cell::RefCell,
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::Instant,
};
use windows::Win32::{
    Foundation::{LPARAM, LRESULT, POINT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
        WindowsAndMessaging::*,
    },
};

thread_local! {
    static EFFECTS: RefCell<Option<Arc<Mutex<Effects>>>> = const { RefCell::new(None) };
}

unsafe extern "system" fn mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32
            && matches!(
                wp.0 as u32,
                WM_LBUTTONDOWN
                    | WM_RBUTTONDOWN
                    | WM_MBUTTONDOWN
                    | WM_LBUTTONUP
                    | WM_RBUTTONUP
                    | WM_MBUTTONUP
            )
        {
            let input = &*(lp.0 as *const MSLLHOOKSTRUCT);
            EFFECTS.with(|slot| {
                if let Some(shared) = slot.borrow().as_ref()
                    && let Ok(mut effects) = shared.lock()
                {
                    let position = [input.pt.x, input.pt.y];
                    let now = Instant::now();
                    match wp.0 as u32 {
                        WM_LBUTTONDOWN => effects.press(Button::Left, position, now),
                        WM_RBUTTONDOWN => effects.press(Button::Right, position, now),
                        WM_MBUTTONDOWN => effects.press(Button::Middle, position, now),
                        WM_LBUTTONUP => effects.release(Button::Left, position, now),
                        WM_RBUTTONUP => effects.release(Button::Right, position, now),
                        WM_MBUTTONUP => effects.release(Button::Middle, position, now),
                        _ => {}
                    }
                }
            });
        }
        // Observing clicks must never consume, replace or inject application input.
        CallNextHookEx(None, code, wp, lp)
    }
}

/// A separate message loop captures even a down/up pair between encoded frames.
/// It exists only for a recording with mouse highlighting enabled.
pub(super) struct MouseInput {
    effects: Arc<Mutex<Effects>>,
    thread_id: u32,
    worker: Option<JoinHandle<()>>,
}
impl MouseInput {
    pub fn new() -> Result<Self> {
        let effects = Arc::new(Mutex::new(Effects::default()));
        let state = effects.clone();
        let (ready, startup) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("recording-mouse".into())
            .spawn(move || unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let mut message = MSG::default();
                let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
                let hook = GetModuleHandleW(None).and_then(|module| {
                    SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), Some(module.into()), 0)
                });
                let hook = match hook {
                    Ok(hook) => hook,
                    Err(error) => {
                        let _ = ready.send(Err(error.to_string()));
                        return;
                    }
                };
                let mut point = POINT::default();
                if GetCursorPos(&mut point).is_ok() {
                    state.lock().unwrap().pointer([point.x, point.y]);
                }
                EFFECTS.with(|slot| *slot.borrow_mut() = Some(state));
                let _ = ready.send(Ok(GetCurrentThreadId()));
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {}
                let _ = UnhookWindowsHookEx(hook);
                EFFECTS.with(|slot| *slot.borrow_mut() = None);
            })
            .context("Не удалось запустить подсветку мыши")?;
        match startup.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                effects,
                thread_id,
                worker: Some(worker),
            }),
            result => {
                let _ = worker.join();
                match result {
                    Ok(Err(error)) => bail!("Не удалось включить подсветку мыши: {error}"),
                    _ => bail!("Контроллер подсветки мыши завершился при запуске"),
                }
            }
        }
    }

    pub fn pause(&self, paused: bool) {
        self.effects.lock().unwrap().pause(paused);
    }

    pub fn composite(&self, frame: &mut [u8], stride: u32, region: Region) {
        let halos = {
            let mut effects = self.effects.lock().unwrap();
            let mut point = POINT::default();
            // Cursor warps (SetCursorPos, remote input and accessibility tools)
            // need not deliver a low-level mouse move. Sample the real position
            // per frame; the hook only needs to preserve button transitions.
            if unsafe { GetCursorPos(&mut point) }.is_ok() {
                effects.pointer([point.x, point.y]);
            }
            effects.sample(Instant::now())
        };
        mouse_effects::composite(frame, stride, region, &halos);
    }
}
impl Drop for MouseInput {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
