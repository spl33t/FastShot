use anyhow::{Result, bail};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, RECT, WPARAM},
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            Input::KeyboardAndMouse::IsWindowEnabled,
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

pub const REASSERT: u32 = WM_APP + 21;
static OWNER: AtomicIsize = AtomicIsize::new(0);
static POSTED: AtomicBool = AtomicBool::new(false);

/// One capture lives in each editor process. Hooks belong to its UI thread and
/// are removed with the hidden owner, before that thread's message loop exits.
pub struct Guard {
    owner: HWND,
    hooks: Vec<HWINEVENTHOOK>,
}

impl Guard {
    pub fn new(owner: HWND) -> Result<Self> {
        if OWNER
            .compare_exchange(0, owner.0 as isize, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            bail!("Контроллер порядка окон уже запущен");
        }
        let mut guard = Self {
            owner,
            hooks: Vec::new(),
        };
        for (first, last) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_OBJECT_SHOW, EVENT_OBJECT_REORDER),
            (EVENT_OBJECT_UNCLOAKED, EVENT_OBJECT_UNCLOAKED),
        ] {
            let hook = unsafe {
                SetWinEventHook(
                    first,
                    last,
                    None,
                    Some(changed),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if hook.is_invalid() {
                bail!("Не удалось включить контроль порядка окон Windows");
            }
            guard.hooks.push(hook);
        }
        Ok(guard)
    }

    pub fn stop(&mut self) {
        for hook in self.hooks.drain(..) {
            unsafe {
                let _ = UnhookWinEvent(hook);
            }
        }
        let _ = OWNER.compare_exchange(
            self.owner.0 as isize,
            0,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        POSTED.store(false, Ordering::Release);
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        self.stop();
    }
}

fn relevant(event: u32, object: i32, child: i32) -> bool {
    event == EVENT_SYSTEM_FOREGROUND
        || (child == 0
            && (object == OBJID_WINDOW.0
                || (event == EVENT_OBJECT_REORDER && object == OBJID_CLIENT.0))
            && matches!(
                event,
                EVENT_OBJECT_SHOW | EVENT_OBJECT_REORDER | EVENT_OBJECT_UNCLOAKED
            ))
}

unsafe extern "system" fn changed(
    _hook: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if !relevant(event, object, child) || window.is_invalid() {
        return;
    }
    unsafe {
        // Ignore cursor/child-control activity and ordinary background windows.
        if event != EVENT_SYSTEM_FOREGROUND
            && window != GetDesktopWindow()
            && (GetAncestor(window, GA_ROOT) != window
                || GetWindowLongPtrW(window, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize == 0)
        {
            return;
        }
    }
    request();
}

pub fn request() {
    let owner = HWND(OWNER.load(Ordering::Acquire) as *mut _);
    if owner.is_invalid() || POSTED.swap(true, Ordering::AcqRel) {
        return;
    }
    if unsafe { PostMessageW(Some(owner), REASSERT, WPARAM(0), LPARAM(0)) }.is_err() {
        POSTED.store(false, Ordering::Release);
    }
}

pub fn bind(owner: HWND, root: HWND) -> Result<()> {
    unsafe {
        SetPropW(owner, w!("FastShot.Canvas"), Some(HANDLE(root.0)))?;
    }
    Ok(())
}

pub fn remember_palette(root: HWND, palette: HWND) {
    unsafe {
        let _ = SetPropW(root, w!("FastShot.Palette"), Some(HANDLE(palette.0)));
    }
    request();
}

pub fn dispatch(owner: HWND) {
    enforce(owner, false);
    // Keep coalescing while SetWindowPos synchronously dispatches window events.
    POSTED.store(false, Ordering::Release);
}

fn cloaked(window: HWND) -> bool {
    let mut value = 0u32;
    unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&mut value as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && value != 0
    }
}

pub fn enforce(owner: HWND, first_frame: bool) {
    unsafe {
        let root = HWND(GetPropW(owner, w!("FastShot.Canvas")).0);
        if !IsWindow(Some(root)).as_bool()
            || !IsWindowEnabled(root).as_bool()
            || !GetPropW(root, w!("FastShot.Closing")).is_invalid()
            || (!first_frame && (!IsWindowVisible(root).as_bool() || cloaked(root)))
        {
            return;
        }
        let palette = HWND(GetPropW(root, w!("FastShot.Palette")).0);
        let palette_visible = IsWindow(Some(palette)).as_bool()
            && IsWindowVisible(palette).as_bool()
            && GetWindow(palette, GW_OWNER).ok() == Some(root);
        let mut bounds = RECT::default();
        if GetWindowRect(root, &mut bounds).is_err() {
            return;
        }
        let mut above_root = true;
        let mut palette_above = false;
        let mut controller = None;
        let mut controller_above = false;
        let mut covered = false;
        unsafe extern "system" fn collect(window: HWND, parameter: LPARAM) -> windows::core::BOOL {
            unsafe {
                (*(parameter.0 as *mut Vec<HWND>)).push(window);
            }
            true.into()
        }
        let mut windows = Vec::new();
        if EnumWindows(
            Some(collect),
            LPARAM((&mut windows as *mut Vec<HWND>) as isize),
        )
        .is_err()
        {
            return;
        }
        for window in windows {
            if window == root {
                above_root = false;
            } else if window == palette {
                palette_above = above_root;
            } else if IsWindowVisible(window).as_bool() && !cloaked(window) {
                // The visible Stop/Restart controller must stay accessible in
                // gated Windows tests; unmarked test fixtures use normal rules.
                if !GetPropW(window, w!("FastShot.InteractiveTestController")).is_invalid() {
                    if controller.is_none() {
                        controller = Some(window);
                        controller_above = above_root;
                    }
                } else if above_root
                    && GetWindowLongPtrW(window, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0
                {
                    let mut process = 0;
                    GetWindowThreadProcessId(window, Some(&mut process));
                    let mut rect = RECT::default();
                    if process != windows::Win32::System::Threading::GetCurrentProcessId()
                        && GetWindowRect(window, &mut rect).is_ok()
                        && rect.left < bounds.right
                        && rect.right > bounds.left
                        && rect.top < bounds.bottom
                        && rect.bottom > bounds.top
                    {
                        covered = true;
                    }
                }
            }
        }
        let topmost = GetWindowLongPtrW(root, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0;
        if !first_frame
            && !covered
            && topmost
            && (!palette_visible || palette_above)
            && (controller.is_none() || controller_above)
        {
            return;
        }
        let anchor = controller.unwrap_or(HWND_TOPMOST);
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        let _ = SetWindowPos(root, Some(anchor), 0, 0, 0, 0, flags);
        if palette_visible {
            let _ = SetWindowPos(palette, Some(anchor), 0, 0, 0, 0, flags);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cursor_and_child_events_do_not_request_reordering() {
        assert!(relevant(EVENT_SYSTEM_FOREGROUND, OBJID_CLIENT.0, 0));
        assert!(relevant(EVENT_OBJECT_SHOW, OBJID_WINDOW.0, 0));
        assert!(relevant(EVENT_OBJECT_REORDER, OBJID_CLIENT.0, 0));
        assert!(!relevant(EVENT_OBJECT_REORDER, OBJID_CURSOR.0, 0));
        assert!(!relevant(EVENT_OBJECT_LOCATIONCHANGE, OBJID_CURSOR.0, 0));
        assert!(!relevant(EVENT_OBJECT_LOCATIONCHANGE, OBJID_WINDOW.0, 0));
        assert!(!relevant(EVENT_OBJECT_LOCATIONCHANGE, OBJID_CLIENT.0, 0));
        assert!(!relevant(EVENT_OBJECT_SHOW, OBJID_WINDOW.0, 1));
        assert!(!relevant(EVENT_OBJECT_NAMECHANGE, OBJID_WINDOW.0, 0));
    }
}
