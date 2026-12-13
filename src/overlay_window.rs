use crate::native::{Capture, NativeWindow};
use anyhow::{Context, Result, bail};
use eframe::{egui, egui_wgpu};
use std::{
    mem::size_of,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicIsize, Ordering},
    },
};
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Dwm::{
            DWMWA_CLOAK, DWMWA_CLOAKED, DWMWA_TRANSITIONS_FORCEDISABLED, DwmFlush,
            DwmGetWindowAttribute, DwmSetWindowAttribute,
        },
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentProcessId},
        UI::{
            HiDpi::GetDpiForWindow,
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const PRESENT_FRAME: u32 = WM_APP + 20;
const TOOL_WINDOW_SUBCLASS: usize = 0x4653_4F56;

unsafe extern "system" fn overlay_proc(
    window: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    unsafe {
        if message == WM_STYLECHANGING && wp.0 as i32 == GWL_EXSTYLE.0 && lp.0 != 0 {
            // winit rebuilds extended styles when switching mouse passthrough.
            // Keep the overlay a tool window so Chromium does not treat its
            // transparent desktop-sized surface as an opaque occluding window.
            let styles = &mut *(lp.0 as *mut STYLESTRUCT);
            styles.styleNew |= WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0;
        } else if message == WM_WINDOWPOSCHANGED || (message == WM_ENABLE && wp.0 != 0) {
            crate::window_stack::request();
        } else if message == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(window, Some(overlay_proc), TOOL_WINDOW_SUBCLASS);
        }
        DefSubclassProc(window, message, wp, lp)
    }
}

/// A hidden owner keeps the capture out of the taskbar and Alt+Tab without
/// modifying the renderer's window styles every time its state changes.
pub struct OverlayHost {
    window: NativeWindow,
    stack: crate::window_stack::Guard,
}

unsafe extern "system" fn host_proc(owner: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if message == crate::window_stack::REASSERT {
            crate::window_stack::dispatch(owner);
            return LRESULT(0);
        }
        if message == PRESENT_FRAME {
            let target = HWND(wp.0 as *mut std::ffi::c_void);
            if IsWindow(Some(target)).as_bool()
                && GetWindow(target, GW_OWNER).is_ok_and(|value| value == owner)
                && GetPropW(target, w!("FastShot.Closing")).is_invalid()
            {
                // This posted message is dispatched after the renderer has
                // submitted the frame and returned to the native message loop.
                let _ = DwmFlush();
                crate::window_stack::enforce(owner, true);
                let cloak = 0_i32;
                if DwmSetWindowAttribute(
                    target,
                    DWMWA_CLOAK,
                    (&cloak as *const i32).cast(),
                    size_of::<i32>() as u32,
                )
                .is_ok()
                {
                    // Also handles launchers whose startup show-state is Hidden.
                    let _ = ShowWindow(target, SW_SHOWNOACTIVATE);
                    let _ = SetForegroundWindow(target);
                }
            }
            return LRESULT(0);
        }
        DefWindowProcW(owner, message, wp, lp)
    }
}

impl OverlayHost {
    pub fn new(capture: &Capture) -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(host_proc),
                hInstance: instance.into(),
                lpszClassName: w!("FastShotCaptureHost"),
                ..Default::default()
            };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class.lpszClassName,
                w!("FastShot capture host"),
                WS_POPUP,
                capture.x,
                capture.y,
                1,
                1,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .context("Не удалось подготовить окно захвата")?;
            let stack = match crate::window_stack::Guard::new(hwnd) {
                Ok(stack) => stack,
                Err(error) => {
                    let _ = DestroyWindow(hwnd);
                    return Err(error);
                }
            };
            Ok(Self {
                window: NativeWindow(hwnd.0 as isize),
                stack,
            })
        }
    }

    pub fn window(&self) -> NativeWindow {
        self.window
    }

    pub fn viewport(&self, capture: &Capture) -> egui::ViewportBuilder {
        let scale = unsafe { GetDpiForWindow(HWND(self.window.0 as *mut _)) }.max(96) as f32 / 96.0;
        egui::ViewportBuilder::default()
            .with_title("FastShot")
            .with_position([capture.x as f32 / scale, capture.y as f32 / scale])
            .with_inner_size([
                capture.image.width() as f32 / scale,
                capture.image.height() as f32 / scale,
            ])
            .with_clamp_size_to_monitor_size(false)
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(false)
            .with_visible(false)
    }
}

impl Drop for OverlayHost {
    fn drop(&mut self) {
        self.stack.stop();
        unsafe {
            let _ = DestroyWindow(HWND(self.window.0 as *mut _));
        }
    }
}

#[derive(Clone)]
pub struct Presentation {
    owner: NativeWindow,
    window: NativeWindow,
    posted: Arc<AtomicBool>,
    palette: Arc<AtomicIsize>,
    size_bar: Arc<AtomicIsize>,
}

impl Presentation {
    /// Keep the native floating palette owned by the canvas. Windows then keeps
    /// it above its transparent owner even when drawing focuses the canvas.
    pub fn own_palette(&self) {
        self.own_control("FastShot — Инструменты", &self.palette);
    }

    pub fn own_size_bar(&self) {
        self.own_control("FastShot — Размер", &self.size_bar);
    }

    fn own_control(&self, title: &str, storage: &AtomicIsize) {
        let cached = HWND(storage.load(Ordering::Relaxed) as *mut _);
        if !cached.is_invalid()
            && unsafe {
                IsWindow(Some(cached)).as_bool()
                    && GetWindow(cached, GW_OWNER).ok() == Some(HWND(self.window.0 as *mut _))
            }
        {
            return;
        }
        struct Find {
            root: HWND,
            found: Option<HWND>,
            title: String,
        }
        unsafe extern "system" fn find(window: HWND, parameter: LPARAM) -> windows::core::BOOL {
            unsafe {
                let state = &mut *(parameter.0 as *mut Find);
                let mut process = 0;
                GetWindowThreadProcessId(window, Some(&mut process));
                if process == GetCurrentProcessId() && window != state.root {
                    let mut title = [0u16; 128];
                    let length = GetWindowTextW(window, &mut title);
                    if String::from_utf16_lossy(&title[..length as usize]) == state.title {
                        state.found = Some(window);
                        return false.into();
                    }
                }
                true.into()
            }
        }
        unsafe {
            let root = HWND(self.window.0 as *mut _);
            let mut state = Find {
                root,
                found: None,
                title: title.to_owned(),
            };
            let _ = EnumWindows(Some(find), LPARAM((&mut state as *mut Find) as isize));
            if let Some(window) = state.found {
                storage.store(window.0 as isize, Ordering::Relaxed);
                if title == "FastShot — Инструменты" {
                    crate::window_stack::remember_palette(root, window);
                }
                if GetWindow(window, GW_OWNER).ok() != Some(root) {
                    SetWindowLongPtrW(window, GWLP_HWNDPARENT, root.0 as isize);
                    let _ = SetWindowPos(
                        window,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
                let mut affinity = 0;
                if GetWindowDisplayAffinity(root, &mut affinity).is_ok() && affinity != 0 {
                    let _ = SetWindowDisplayAffinity(window, WINDOW_DISPLAY_AFFINITY(affinity));
                }
            }
        }
    }

    /// Capture the current desktop without our annotation layer or its palette.
    /// Cloaking keeps the composition surfaces alive and also works on older
    /// Windows 10 versions which cannot exclude windows from screen capture.
    pub fn snapshot(&self, include_cursor: bool) -> Result<image::RgbaImage> {
        unsafe extern "system" fn collect(hwnd: HWND, lp: LPARAM) -> windows::core::BOOL {
            unsafe {
                let mut process = 0;
                GetWindowThreadProcessId(hwnd, Some(&mut process));
                let mut cloaked = 0_u32;
                if process == GetCurrentProcessId()
                    && IsWindowVisible(hwnd).as_bool()
                    && DwmGetWindowAttribute(
                        hwnd,
                        DWMWA_CLOAKED,
                        (&mut cloaked as *mut u32).cast(),
                        size_of::<u32>() as u32,
                    )
                    .is_ok()
                    && cloaked == 0
                {
                    (*(lp.0 as *mut Vec<HWND>)).push(hwnd);
                }
                true.into()
            }
        }
        struct Restore(Vec<HWND>);
        impl Drop for Restore {
            fn drop(&mut self) {
                unsafe {
                    let value = 0_i32;
                    for window in &self.0 {
                        let _ = DwmSetWindowAttribute(
                            *window,
                            DWMWA_CLOAK,
                            (&value as *const i32).cast(),
                            size_of::<i32>() as u32,
                        );
                    }
                    let _ = DwmFlush();
                    crate::window_stack::request();
                }
            }
        }
        unsafe {
            let mut rect = windows::Win32::Foundation::RECT::default();
            GetWindowRect(HWND(self.window.0 as *mut _), &mut rect)?;
            let mut windows = Vec::new();
            EnumWindows(
                Some(collect),
                LPARAM((&mut windows as *mut Vec<HWND>) as isize),
            )?;
            let restore = Restore(windows);
            let value = 1_i32;
            for window in &restore.0 {
                DwmSetWindowAttribute(
                    *window,
                    DWMWA_CLOAK,
                    (&value as *const i32).cast(),
                    size_of::<i32>() as u32,
                )?;
            }
            DwmFlush()?;
            let capture = crate::native::capture_desktop_with_cursor(include_cursor)?;
            let x = rect.left - capture.x;
            let y = rect.top - capture.y;
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            if x < 0
                || y < 0
                || width <= 0
                || height <= 0
                || x as u64 + width as u64 > capture.image.width() as u64
                || y as u64 + height as u64 > capture.image.height() as u64
            {
                bail!("Размер рабочего стола изменился. Начните новый захват.")
            }
            Ok(image::imageops::crop_imm(
                &capture.image,
                x as u32,
                y as u32,
                width as u32,
                height as u32,
            )
            .to_image())
        }
    }

    pub fn focus_drawing(&self, drawing: bool) {
        crate::window_stack::request();
        unsafe {
            let root = HWND(self.window.0 as *mut _);
            if drawing {
                let _ = SetForegroundWindow(root);
            } else {
                let mut point = windows::Win32::Foundation::POINT::default();
                let _ = GetCursorPos(&mut point);
                let mut below = GetWindow(root, GW_HWNDNEXT).ok();
                while let Some(window) = below {
                    let mut process = 0;
                    GetWindowThreadProcessId(window, Some(&mut process));
                    let mut rect = windows::Win32::Foundation::RECT::default();
                    if process != GetCurrentProcessId()
                        && IsWindowVisible(window).as_bool()
                        && GetWindowRect(window, &mut rect).is_ok()
                        && point.x >= rect.left
                        && point.x < rect.right
                        && point.y >= rect.top
                        && point.y < rect.bottom
                    {
                        let _ = SetForegroundWindow(window);
                        break;
                    }
                    below = GetWindow(window, GW_HWNDNEXT).ok();
                }
            }
        }
    }

    pub fn exclude_from_recording(&self, exclude: bool) -> Result<()> {
        self.own_palette();
        self.own_size_bar();
        let windows = [
            HWND(self.window.0 as *mut _),
            HWND(self.palette.load(Ordering::Relaxed) as *mut _),
            HWND(self.size_bar.load(Ordering::Relaxed) as *mut _),
        ];
        for window in windows
            .into_iter()
            .filter(|window| unsafe { IsWindow(Some(*window)).as_bool() })
        {
            if let Err(error) = unsafe {
                SetWindowDisplayAffinity(
                    window,
                    if exclude {
                        WDA_EXCLUDEFROMCAPTURE
                    } else {
                        WDA_NONE
                    },
                )
            } {
                if exclude {
                    for window in windows
                        .into_iter()
                        .filter(|window| unsafe { IsWindow(Some(*window)).as_bool() })
                    {
                        unsafe {
                            let _ = SetWindowDisplayAffinity(window, WDA_NONE);
                        }
                    }
                }
                return Err(error).context("Не удалось исключить панель из видео. Для записи требуется Windows 10 версии 2004 или новее.");
            }
        }
        Ok(())
    }

    pub fn recording_state(&self, state: isize) {
        unsafe {
            let window = HWND(self.window.0 as *mut _);
            if GetPropW(window, w!("FastShot.Recording.State")).0 as isize != state {
                if state == 0 {
                    let _ = RemovePropW(window, w!("FastShot.Recording.State"));
                } else {
                    let _ = SetPropW(
                        window,
                        w!("FastShot.Recording.State"),
                        Some(HANDLE(state as *mut _)),
                    );
                }
            }
        }
    }

    pub fn prepare(owner: NativeWindow, window: NativeWindow, capture: &Capture) -> Result<Self> {
        unsafe {
            let hwnd = HWND(window.0 as *mut _);
            if !SetWindowSubclass(hwnd, Some(overlay_proc), TOOL_WINDOW_SUBCLASS, 0).as_bool() {
                bail!("Не удалось настроить окно слоя рисования.");
            }
            SetWindowLongPtrW(
                hwnd,
                GWL_EXSTYLE,
                GetWindowLongPtrW(hwnd, GWL_EXSTYLE) | WS_EX_TOOLWINDOW.0 as isize,
            );
            let enabled = 1_i32;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_CLOAK,
                (&enabled as *const i32).cast(),
                size_of::<i32>() as u32,
            )
            .context("Не удалось скрыть подготовку кадра захвата")?;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&enabled as *const i32).cast(),
                size_of::<i32>() as u32,
            )?;
            SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, owner.0);
            crate::window_stack::bind(HWND(owner.0 as *mut _), hwnd)?;
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                capture.x,
                capture.y,
                capture.image.width() as i32,
                capture.image.height() as i32,
                SWP_NOACTIVATE,
            )?;
        }
        Ok(Self {
            owner,
            window,
            posted: Arc::new(AtomicBool::new(false)),
            palette: Arc::new(AtomicIsize::new(0)),
            size_bar: Arc::new(AtomicIsize::new(0)),
        })
    }

    pub fn paint(&self, ctx: &egui::Context) {
        if self.posted.load(Ordering::Acquire) {
            return;
        }
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::new("present-capture"),
        ))
        .add(egui_wgpu::Callback::new_paint_callback(
            ctx.content_rect(),
            PresentPaint(self.clone()),
        ));
    }

    /// Cloak before painting a closing frame or destroying the GPU surface.
    /// Keep WS_VISIBLE until teardown: ShowWindow(SW_HIDE) can stall DXGI.
    pub fn hide(&self) {
        unsafe {
            hide_window(HWND(self.window.0 as *mut _), HWND(self.owner.0 as *mut _));
        }
    }
}

unsafe fn hide_window(hwnd: HWND, owner: HWND) {
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return;
        }
        let _ = SetPropW(hwnd, w!("FastShot.Closing"), Some(HANDLE(owner.0)));
        let cloak = 1_i32;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            (&cloak as *const i32).cast(),
            size_of::<i32>() as u32,
        );
        let _ = DwmFlush();
    }
}

struct PresentPaint(Presentation);
impl egui_wgpu::CallbackTrait for PresentPaint {
    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        _pass: &mut wgpu::RenderPass<'static>,
        _resources: &egui_wgpu::CallbackResources,
    ) {
        let presentation = &self.0;
        if !presentation.posted.swap(true, Ordering::AcqRel) {
            let result = unsafe {
                PostMessageW(
                    Some(HWND(presentation.owner.0 as *mut _)),
                    PRESENT_FRAME,
                    WPARAM(presentation.window.0 as usize),
                    LPARAM(0),
                )
            };
            if result.is_err() {
                presentation.posted.store(false, Ordering::Release);
            }
        }
    }
}

pub fn renderer_options() -> egui_wgpu::WgpuConfiguration {
    let default_descriptor = egui_wgpu::WgpuSetupCreateNew::default().device_descriptor;
    egui_wgpu::WgpuConfiguration {
        // DX12 supports Mailbox: present the newest frame to the compositor
        // without letting stale pointer positions accumulate in a FIFO queue.
        present_mode: wgpu::PresentMode::Mailbox,
        desired_maximum_frame_latency: Some(1),
        wgpu_setup: egui_wgpu::WgpuSetupCreateNew {
            power_preference: wgpu::PowerPreference::LowPower,
            device_descriptor: Arc::new(move |adapter| {
                crate::memory_profile::mark("graphics_adapter_ready_before_device");
                let mut descriptor = default_descriptor(adapter);
                // DX12's performance preset reserves 256/64 MiB allocation
                // blocks. A screenshot editor needs much smaller pools.
                descriptor.memory_hints = wgpu::MemoryHints::MemoryUsage;
                // The DX12 default also allocates a million binding slots up
                // front. 65K leaves room for tens of thousands of layer textures.
                descriptor.required_limits.max_non_sampler_bindings = 65_536;
                descriptor
            }),
            instance_descriptor: wgpu::InstanceDescriptor {
                backends: wgpu::Backends::DX12,
                backend_options: wgpu::BackendOptions {
                    dx12: wgpu::Dx12BackendOptions {
                        // Use the compiler shipped with Windows; no runtime download.
                        shader_compiler: wgpu::Dx12Compiler::Fxc,
                        // A composition swapchain cannot switch the monitor into
                        // exclusive fullscreen when the borderless window is shown.
                        presentation_system: wgpu_types::Dx12SwapchainKind::DxgiFromVisual,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        }
        .into(),
        ..Default::default()
    }
}
