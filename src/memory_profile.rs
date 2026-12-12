//! Opt-in diagnostic build only. Allocation ownership survives scope changes,
//! reallocations and cross-thread frees. Normal releases use no-op checkpoints.
#[derive(Clone, Copy)]
#[allow(dead_code)]
#[repr(usize)]
pub enum Part {
    Other,
    Settings,
    OcrRuntime,
    CaptureInput,
    Capture,
    Fonts,
    OcrLanguages,
    NativeWindows,
    Renderer,
    FontDefinitions,
    TextureCpu,
    EditorState,
    FrameUi,
    Profiler,
    Test,
}

#[cfg(not(feature = "memory-profile"))]
#[inline]
pub fn within<T>(_: Part, action: impl FnOnce() -> T) -> T {
    action()
}
#[cfg(not(feature = "memory-profile"))]
#[inline]
pub fn mark(_: &str) {}
#[cfg(not(feature = "memory-profile"))]
#[inline]
pub fn detail(_: &str, _: impl FnOnce() -> serde_json::Value) {}
#[cfg(not(feature = "memory-profile"))]
#[inline]
pub fn gpu(_: &str, _: Option<&eframe::egui_wgpu::RenderState>) {}
#[cfg(not(feature = "memory-profile"))]
#[inline]
pub fn frame(_: &eframe::egui::Context, _: &eframe::Frame, _: impl FnOnce() -> serde_json::Value) {}

#[cfg(feature = "memory-profile")]
pub use enabled::{detail, frame, gpu, graphics_probe, mark, within};

#[cfg(feature = "memory-profile")]
mod enabled {
    use super::Part;
    use serde_json::{Value, json};
    use std::{
        alloc::{GlobalAlloc, Layout, System},
        cell::Cell,
        fs::OpenOptions,
        io::Write,
        mem::size_of,
        path::PathBuf,
        ptr,
        sync::{
            OnceLock,
            atomic::{AtomicUsize, Ordering},
        },
        time::Instant,
    };
    use windows::Win32::{
        Foundation::LUID,
        Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
            DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3,
            IDXGIFactory4,
        },
        System::{
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
            Threading::GetCurrentProcess,
        },
    };

    const N: usize = 15;
    const NAMES: [&str; N] = [
        "other_and_worker_threads",
        "settings",
        "ocr_runtime",
        "capture_input",
        "desktop_capture",
        "font_files_and_ab_glyph",
        "ocr_languages",
        "native_windows",
        "eframe_winit_wgpu",
        "egui_font_definitions",
        "cpu_texture_uploads",
        "editor_state",
        "egui_frames_fonts_layout_meshes",
        "profiler",
        "allocator_test",
    ];
    static LIVE: [AtomicUsize; N] = [const { AtomicUsize::new(0) }; N];
    static PEAK: [AtomicUsize; N] = [const { AtomicUsize::new(0) }; N];
    static COUNT: [AtomicUsize; N] = [const { AtomicUsize::new(0) }; N];
    static HEADER_BYTES: AtomicUsize = AtomicUsize::new(0);
    thread_local! { static CURRENT: Cell<usize> = const { Cell::new(0) }; }

    #[derive(Clone, Copy)]
    #[repr(C)]
    struct Header {
        size: usize,
        total: usize,
        offset: usize,
        align: usize,
        owner: usize,
    }
    struct Tracking;
    #[global_allocator]
    static ALLOCATOR: Tracking = Tracking;
    fn expanded(layout: Layout) -> Option<(Layout, usize)> {
        let align = layout.align().max(std::mem::align_of::<Header>());
        let offset = size_of::<Header>().checked_add(align - 1)? & !(align - 1);
        Some((
            Layout::from_size_align(offset.checked_add(layout.size())?, align).ok()?,
            offset,
        ))
    }
    fn add(owner: usize, bytes: usize) {
        let value = LIVE[owner].fetch_add(bytes, Ordering::Relaxed) + bytes;
        PEAK[owner].fetch_max(value, Ordering::Relaxed);
    }
    unsafe impl GlobalAlloc for Tracking {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            unsafe { self.allocate(layout, false) }
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            unsafe { self.allocate(layout, true) }
        }
        unsafe fn dealloc(&self, address: *mut u8, _: Layout) {
            unsafe {
                let h = address.sub(size_of::<Header>()).cast::<Header>().read();
                LIVE[h.owner].fetch_sub(h.size, Ordering::Relaxed);
                COUNT[h.owner].fetch_sub(1, Ordering::Relaxed);
                HEADER_BYTES.fetch_sub(h.offset, Ordering::Relaxed);
                System.dealloc(
                    address.sub(h.offset),
                    Layout::from_size_align_unchecked(h.total, h.align),
                );
            }
        }
        unsafe fn realloc(&self, address: *mut u8, _: Layout, size: usize) -> *mut u8 {
            unsafe {
                let mut h = address.sub(size_of::<Header>()).cast::<Header>().read();
                let Some(total) = h.offset.checked_add(size) else {
                    return ptr::null_mut();
                };
                if Layout::from_size_align(total, h.align).is_err() {
                    return ptr::null_mut();
                }
                let base = System.realloc(
                    address.sub(h.offset),
                    Layout::from_size_align_unchecked(h.total, h.align),
                    total,
                );
                if base.is_null() {
                    return base;
                }
                if size >= h.size {
                    add(h.owner, size - h.size);
                } else {
                    LIVE[h.owner].fetch_sub(h.size - size, Ordering::Relaxed);
                }
                h.size = size;
                h.total = total;
                let user = base.add(h.offset);
                user.sub(size_of::<Header>()).cast::<Header>().write(h);
                user
            }
        }
    }
    impl Tracking {
        unsafe fn allocate(&self, layout: Layout, zeroed: bool) -> *mut u8 {
            unsafe {
                let Some((combined, offset)) = expanded(layout) else {
                    return ptr::null_mut();
                };
                let base = if zeroed {
                    System.alloc_zeroed(combined)
                } else {
                    System.alloc(combined)
                };
                if base.is_null() {
                    return base;
                }
                let owner = CURRENT.try_with(Cell::get).unwrap_or(0);
                let user = base.add(offset);
                user.sub(size_of::<Header>())
                    .cast::<Header>()
                    .write(Header {
                        size: layout.size(),
                        total: combined.size(),
                        offset,
                        align: combined.align(),
                        owner,
                    });
                add(owner, layout.size());
                COUNT[owner].fetch_add(1, Ordering::Relaxed);
                HEADER_BYTES.fetch_add(offset, Ordering::Relaxed);
                user
            }
        }
    }
    pub fn within<T>(part: Part, action: impl FnOnce() -> T) -> T {
        struct Restore(usize);
        impl Drop for Restore {
            fn drop(&mut self) {
                let _ = CURRENT.try_with(|v| v.set(self.0));
            }
        }
        let previous = CURRENT.with(|v| v.replace(part as usize));
        let _restore = Restore(previous);
        action()
    }
    static OUTPUT: OnceLock<Option<PathBuf>> = OnceLock::new();
    static START: OnceLock<Instant> = OnceLock::new();
    static FRAMES: AtomicUsize = AtomicUsize::new(0);
    static STEADY: AtomicUsize = AtomicUsize::new(0);
    fn output() -> Option<&'static PathBuf> {
        OUTPUT
            .get_or_init(|| std::env::var_os("FASTSHOT_MEMORY_PROFILE").map(PathBuf::from))
            .as_ref()
    }
    fn process() -> Value {
        let mut counters = PROCESS_MEMORY_COUNTERS_EX {
            cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        match unsafe {
            GetProcessMemoryInfo(
                GetCurrentProcess(),
                (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
                counters.cb,
            )
        } {
            Ok(()) => {
                json!({"working_set":counters.WorkingSetSize,"private_commit":counters.PrivateUsage,"peak_working_set":counters.PeakWorkingSetSize})
            }
            Err(e) => json!({"error":e.to_string()}),
        }
    }
    pub fn mark(stage: &str) {
        detail(stage, || Value::Null);
    }
    pub fn detail(stage: &str, data: impl FnOnce() -> Value) {
        within(Part::Profiler, || {
            let Some(path) = output() else {
                return;
            };
            let started = START.get_or_init(Instant::now);
            let process = process();
            let parts: Vec<_> = (0..N).map(|i|json!({"name":NAMES[i],
                "live_bytes":LIVE[i].load(Ordering::Relaxed),"peak_bytes":PEAK[i].load(Ordering::Relaxed),
                "live_allocations":COUNT[i].load(Ordering::Relaxed)})).collect();
            let record = json!({"stage":stage,"pid":std::process::id(),"elapsed_ms":started.elapsed().as_secs_f64()*1000.0,
                "process":process,"rust_allocations":parts,"allocation_header_bytes":HEADER_BYTES.load(Ordering::Relaxed),"detail":data()});
            let write = (|| -> anyhow::Result<()> {
                let mut file = OpenOptions::new().create(true).append(true).open(path)?;
                serde_json::to_writer(&mut file, &record)?;
                file.write_all(b"\n")?;
                Ok(())
            })();
            if let Err(error) = write {
                eprintln!("Memory profile: {error:#}");
            }
        });
    }
    fn graphics(state: &eframe::egui_wgpu::RenderState) -> Value {
        let report = state.device.generate_allocator_report().map(|r|json!({
            "allocated_bytes":r.total_allocated_bytes,"reserved_bytes":r.total_reserved_bytes,
            "allocations":r.allocations.iter().map(|a|json!({"name":a.name,"bytes":a.size})).collect::<Vec<_>>(),
            "blocks":r.blocks.iter().map(|b|b.size).collect::<Vec<_>>() }));
        let counters = state.device.get_internal_counters().hal;
        let info = state.adapter.get_info();
        let video = (|| -> anyhow::Result<Value> {
            // The HAL and app use different windows crate versions. Only copy
            // the adapter LUID; use our own typed DXGI interfaces afterwards.
            let hal = unsafe { state.device.as_hal::<wgpu::hal::api::Dx12>() }
                .ok_or_else(|| anyhow::anyhow!("Not DX12"))?;
            let id = unsafe { hal.raw_device().GetAdapterLuid() };
            let factory: IDXGIFactory4 = unsafe { CreateDXGIFactory1()? };
            let adapter: IDXGIAdapter3 = unsafe {
                factory.EnumAdapterByLuid(LUID {
                    LowPart: id.LowPart,
                    HighPart: id.HighPart,
                })?
            };
            let mut local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            let mut nonlocal = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            unsafe {
                adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut local)?;
                adapter.QueryVideoMemoryInfo(
                    0,
                    DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL,
                    &mut nonlocal,
                )?;
            }
            Ok(
                json!({"local_usage":local.CurrentUsage,"nonlocal_usage":nonlocal.CurrentUsage,"note":"GPU usage overlaps system RAM on UMA; do not add to process working set"}),
            )
        })();
        json!({"adapter":info.name,"device_type":format!("{:?}",info.device_type),
            "available_adapters":state.available_adapters.iter().map(|a| {let i=a.get_info();json!({"name":i.name,"type":format!("{:?}",i.device_type)})}).collect::<Vec<_>>(),
            "allocator":report,"buffers_bytes":counters.buffer_memory.read(),"textures_bytes":counters.texture_memory.read(),
            "texture_count":counters.textures.read(),"buffer_count":counters.buffers.read(),"video":video.unwrap_or_else(|e|json!({"error":e.to_string()}))})
    }
    pub fn gpu(stage: &str, state: Option<&eframe::egui_wgpu::RenderState>) {
        detail(stage, || state.map(graphics).unwrap_or(Value::Null));
    }
    pub fn graphics_probe() -> anyhow::Result<()> {
        use std::{
            future::Future,
            sync::Arc,
            task::{Context, Poll, Wake, Waker},
        };
        fn wait<F: Future>(future: F) -> F::Output {
            struct Notify(std::thread::Thread);
            impl Wake for Notify {
                fn wake(self: Arc<Self>) {
                    self.0.unpark();
                }
            }
            let waker = Waker::from(Arc::new(Notify(std::thread::current())));
            let mut context = Context::from_waker(&waker);
            let mut future = std::pin::pin!(future);
            loop {
                match future.as_mut().poll(&mut context) {
                    Poll::Ready(value) => return value,
                    Poll::Pending => std::thread::park(),
                }
            }
        }
        let _runtime = crate::ocr::Runtime::new()?;
        mark("probe_start");
        {
            let factory: IDXGIFactory4 = unsafe { CreateDXGIFactory1()? };
            detail("probe_dxgi_factory", || {
                let mut adapters = Vec::new();
                for index in 0..16 {
                    let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
                        break;
                    };
                    if let Ok(desc) = unsafe { adapter.GetDesc1() } {
                        let end = desc
                            .Description
                            .iter()
                            .position(|c| *c == 0)
                            .unwrap_or(desc.Description.len());
                        adapters.push(json!({"name":String::from_utf16_lossy(&desc.Description[..end]),"vendor":desc.VendorId,"device":desc.DeviceId,"flags":desc.Flags}));
                    }
                }
                json!({"adapters":adapters})
            });
        }
        within(Part::Renderer, || -> anyhow::Result<()> {
            let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) =
                crate::overlay_window::renderer_options().wgpu_setup
            else {
                anyhow::bail!("Expected native DX12 setup");
            };
            let instance = wgpu::Instance::new(&setup.instance_descriptor);
            mark("probe_wgpu_instance");
            let adapters = instance.enumerate_adapters(wgpu::Backends::DX12);
            detail(
                "probe_adapters_enumerated",
                || json!({"adapters":adapters.iter().map(|a|{let i=a.get_info();json!({"name":i.name,"type":format!("{:?}",i.device_type)})}).collect::<Vec<_>>()}),
            );
            let adapter = adapters
                .iter()
                .find(|a| a.get_info().device_type == wgpu::DeviceType::IntegratedGpu)
                .or_else(|| adapters.first())
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("No DX12 adapter"))?;
            let (device, queue) =
                wait(adapter.request_device(&(setup.device_descriptor)(&adapter)))?;
            mark("probe_device_no_renderer_no_images");
            // Isolate the cost of candidates without an egui renderer or images.
            // Keep the selected adapter/device alive while releasing the rest.
            drop(adapters);
            mark("probe_unused_adapters_dropped");
            std::thread::sleep(std::time::Duration::from_millis(300));
            mark("probe_unused_adapters_settled");
            drop(queue);
            drop(device);
            drop(adapter);
            drop(instance);
            mark("probe_graphics_dropped");
            Ok(())
        })
    }
    pub fn frame(
        ctx: &eframe::egui::Context,
        frame: &eframe::Frame,
        scene: impl FnOnce() -> Value,
    ) {
        if output().is_none() {
            return;
        }
        let count = FRAMES.fetch_add(1, Ordering::Relaxed);
        let elapsed = START.get_or_init(Instant::now).elapsed().as_secs();
        let done = STEADY.load(Ordering::Relaxed);
        let stage = if count == 0 {
            Some("first_ui_frame")
        } else if done == 0 && elapsed >= 4 {
            STEADY.store(1, Ordering::Relaxed);
            Some("steady_1")
        } else if done == 1 && elapsed >= 8 {
            STEADY.store(2, Ordering::Relaxed);
            Some("steady_2")
        } else {
            None
        };
        if let Some(stage) = stage {
            detail(stage, || {
                let textures: Vec<_> = ctx.tex_manager().read().allocated().map(|(id,t)|json!({"id":format!("{id:?}"),"name":t.name,"bytes":t.bytes_used(),"size":t.size})).collect();
                json!({"scene":scene(),"egui_textures":textures,"gpu":frame.wgpu_render_state().map(graphics)})
            });
        }
        if STEADY.load(Ordering::Relaxed) < 2 {
            ctx.request_repaint_after(std::time::Duration::from_secs(2));
        }
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn allocation_owner_alignment_zeroing_and_reallocation_survive_scope_exit() {
            let initial = LIVE[Part::Test as usize].load(Ordering::Relaxed);
            let layout = Layout::from_size_align(193, 256).unwrap();
            let address = within(Part::Test, || unsafe { ALLOCATOR.alloc_zeroed(layout) });
            assert!(!address.is_null());
            assert_eq!(address as usize % 256, 0);
            unsafe {
                assert!(
                    std::slice::from_raw_parts(address, 193)
                        .iter()
                        .all(|v| *v == 0)
                );
                address.write(123);
                let address = ALLOCATOR.realloc(address, layout, 789);
                assert!(!address.is_null());
                assert_eq!(address as usize % 256, 0);
                assert_eq!(address.read(), 123);
                assert_eq!(
                    LIVE[Part::Test as usize].load(Ordering::Relaxed),
                    initial + 789
                );
                let address =
                    ALLOCATOR.realloc(address, Layout::from_size_align(789, 256).unwrap(), 17);
                assert!(!address.is_null());
                assert_eq!(address.read(), 123);
                assert_eq!(
                    LIVE[Part::Test as usize].load(Ordering::Relaxed),
                    initial + 17
                );
                let address = address as usize;
                std::thread::spawn(move || {
                    ALLOCATOR.dealloc(
                        address as *mut u8,
                        Layout::from_size_align(17, 256).unwrap(),
                    );
                })
                .join()
                .unwrap();
            }
            assert_eq!(LIVE[Part::Test as usize].load(Ordering::Relaxed), initial);
        }
    }
}
