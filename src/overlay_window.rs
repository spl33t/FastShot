use crate::native::{Capture, NativeWindow};
use anyhow::{Context, Result};
use eframe::{egui, egui_wgpu};
use std::{
    mem::size_of,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Dwm::{
            DWMWA_CLOAK, DWMWA_TRANSITIONS_FORCEDISABLED, DwmFlush, DwmSetWindowAttribute,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
    core::w,
};

const PRESENT_FRAME: u32 = WM_APP + 20;

/// A hidden owner keeps the capture out of the taskbar and Alt+Tab without
/// modifying the renderer's window styles every time its state changes.
pub struct OverlayHost(NativeWindow);

unsafe extern "system" fn host_proc(owner: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if message == PRESENT_FRAME {
            let target = HWND(wp.0 as *mut std::ffi::c_void);
            if IsWindow(Some(target)).as_bool()
                && GetWindow(target, GW_OWNER).is_ok_and(|value| value == owner)
                && GetPropW(target, w!("FastShot.Closing")).is_invalid()
            {
                // This posted message is dispatched after the renderer has
                // submitted the frame and returned to the native message loop.
                let _ = DwmFlush();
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
            Ok(Self(NativeWindow(hwnd.0 as isize)))
        }
    }

    pub fn window(&self) -> NativeWindow {
        self.0
    }

    pub fn viewport(&self, capture: &Capture) -> egui::ViewportBuilder {
        let scale = unsafe { GetDpiForWindow(HWND(self.0.0 as *mut _)) }.max(96) as f32 / 96.0;
        egui::ViewportBuilder::default()
            .with_title("FastShot")
            .with_position([capture.x as f32 / scale, capture.y as f32 / scale])
            .with_inner_size([
                capture.image.width() as f32 / scale,
                capture.image.height() as f32 / scale,
            ])
            .with_clamp_size_to_monitor_size(false)
            .with_decorations(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(false)
            .with_visible(false)
    }
}

impl Drop for OverlayHost {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(HWND(self.0.0 as *mut _));
        }
    }
}

#[derive(Clone)]
pub struct Presentation {
    owner: NativeWindow,
    window: NativeWindow,
    posted: Arc<AtomicBool>,
}

impl Presentation {
    pub fn prepare(owner: NativeWindow, window: NativeWindow, capture: &Capture) -> Result<Self> {
        unsafe {
            let hwnd = HWND(window.0 as *mut _);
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
    egui_wgpu::WgpuConfiguration {
        wgpu_setup: egui_wgpu::WgpuSetupCreateNew {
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
