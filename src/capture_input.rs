use anyhow::{Context, Result, bail};
use eframe::egui;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE},
        WindowsAndMessaging::{
            GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY,
        },
    },
};

const ESCAPE: i32 = 1;
const CONTROL: u32 = WM_APP + 10;

#[derive(Default)]
struct Events {
    escapes: AtomicUsize,
    context: Mutex<Option<egui::Context>>,
    error: Mutex<Option<String>>,
}
impl Events {
    fn repaint(&self) {
        if let Some(ctx) = self.context.lock().unwrap().as_ref() {
            ctx.request_repaint();
        }
    }
    fn escape(&self) {
        self.escapes.fetch_add(1, Ordering::Release);
        self.repaint();
    }
}

enum Control {
    Enable(bool, mpsc::Sender<Result<(), String>>),
    Stop,
}

/// Own Escape for one capture session, independently of the foreground window.
/// The message loop also runs while the renderer is starting or is unfocused.
pub struct CaptureInput {
    events: Arc<Events>,
    sender: mpsc::Sender<Control>,
    thread_id: u32,
    worker: Option<JoinHandle<()>>,
}

impl CaptureInput {
    pub fn new() -> Result<Self> {
        let events = Arc::new(Events::default());
        let state = events.clone();
        let (sender, receiver) = mpsc::channel();
        let (ready, startup) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("capture-input".into())
            .spawn(move || unsafe {
                let mut message = MSG::default();
                // Create the thread's queue before exposing its ID to other threads.
                let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
                if let Err(error) = RegisterHotKey(None, ESCAPE, MOD_NOREPEAT, VK_ESCAPE.0 as u32) {
                    let _ =
                        ready.send(Err(format!("Не удалось включить Esc для захвата: {error}")));
                    return;
                }
                let mut enabled = true;
                let _ = ready.send(Ok(GetCurrentThreadId()));
                'messages: while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    if message.message == WM_HOTKEY && message.wParam.0 == ESCAPE as usize {
                        state.escape();
                    } else if message.message == CONTROL {
                        while let Ok(command) = receiver.try_recv() {
                            match command {
                                Control::Stop => break 'messages,
                                Control::Enable(wanted, reply) => {
                                    let result = if wanted == enabled {
                                        Ok(())
                                    } else if wanted {
                                        RegisterHotKey(
                                            None,
                                            ESCAPE,
                                            MOD_NOREPEAT,
                                            VK_ESCAPE.0 as u32,
                                        )
                                    } else {
                                        UnregisterHotKey(None, ESCAPE)
                                    };
                                    if result.is_ok() {
                                        enabled = wanted;
                                        if !enabled {
                                            state.escapes.store(0, Ordering::Release);
                                        }
                                    }
                                    let _ = reply.send(result.map_err(|error| error.to_string()));
                                }
                            }
                        }
                    }
                }
                if enabled {
                    let _ = UnregisterHotKey(None, ESCAPE);
                }
            })
            .context("Не удалось запустить контроллер ввода захвата")?;
        match startup.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                events,
                sender,
                thread_id,
                worker: Some(worker),
            }),
            result => {
                let _ = worker.join();
                match result {
                    Ok(Err(error)) => bail!(error),
                    _ => bail!("Контроллер ввода завершился при запуске"),
                }
            }
        }
    }

    pub fn attach(&self, ctx: &egui::Context) {
        *self.events.context.lock().unwrap() = Some(ctx.clone());
        if self.events.escapes.load(Ordering::Acquire) > 0 {
            ctx.request_repaint();
        }
    }

    pub fn take_escapes(&self) -> usize {
        self.events.escapes.swap(0, Ordering::AcqRel)
    }

    pub fn take_error(&self) -> Option<String> {
        self.events.error.lock().unwrap().take()
    }

    fn enable(&self, enabled: bool) -> Result<()> {
        #[cfg(test)]
        if self.worker.is_none() {
            return Ok(());
        }
        let (reply, result) = mpsc::channel();
        self.sender
            .send(Control::Enable(enabled, reply))
            .context("Контроллер ввода остановлен")?;
        unsafe {
            PostThreadMessageW(self.thread_id, CONTROL, WPARAM(0), LPARAM(0))?;
        }
        result
            .recv()
            .context("Контроллер ввода не ответил")?
            .map_err(anyhow::Error::msg)
    }

    /// Native modal dialogs temporarily own keyboard input themselves.
    pub fn suspend(&self) -> Result<SuspendedInput<'_>> {
        self.enable(false)?;
        Ok(SuspendedInput(self))
    }

    /// With the live pointer tool, the underlying application owns Escape and the mouse.
    pub fn set_escape_enabled(&self, enabled: bool) -> Result<()> {
        self.enable(enabled)
    }

    #[cfg(test)]
    pub fn simulated() -> Self {
        let (sender, _) = mpsc::channel();
        Self {
            events: Arc::new(Events::default()),
            sender,
            thread_id: 0,
            worker: None,
        }
    }

    #[cfg(test)]
    pub fn press_escape(&self) {
        self.events.escape();
    }
}

pub struct SuspendedInput<'a>(&'a CaptureInput);
impl Drop for SuspendedInput<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.0.enable(true) {
            *self.0.events.error.lock().unwrap() =
                Some(format!("Не удалось вернуть Esc захвату: {error}"));
            self.0.events.repaint();
        }
    }
}

impl Drop for CaptureInput {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = self.sender.send(Control::Stop);
            unsafe {
                let _ = PostThreadMessageW(self.thread_id, CONTROL, WPARAM(0), LPARAM(0));
            }
            let _ = worker.join();
        }
    }
}
