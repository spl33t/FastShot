mod annotations;
mod audio;
mod capture;
mod encoder;
mod mouse_effects;
mod mouse_input;

pub use annotations::Scene;
use anyhow::{Context, Result, bail};
pub use audio::{Microphone, microphones};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::RPC_E_CHANGED_MODE,
    System::{
        Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
        SystemInformation::GetLocalTime,
    },
};

struct ComApartment(bool);
impl ComApartment {
    fn new() -> Result<Self> {
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if result == RPC_E_CHANGED_MODE {
            return Ok(Self(false));
        }
        result.ok()?;
        Ok(Self(true))
    }
}
impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    #[default]
    Mp4,
    Gif,
}
impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Gif => "gif",
        }
    }
    pub fn fps(self) -> u32 {
        match self {
            Self::Mp4 => 30,
            Self::Gif => 15,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub format: Format,
    pub system_audio: bool,
    pub microphone: bool,
    pub microphone_id: Option<String>,
    pub include_cursor: bool,
    pub highlight_clicks: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            format: Format::Mp4,
            system_audio: true,
            microphone: true,
            microphone_id: None,
            include_cursor: true,
            highlight_clicks: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}
impl Region {
    pub(crate) fn size(self, format: Format) -> Result<[u32; 2]> {
        if self.width < 2 || self.height < 2 || self.width > 8192 || self.height > 8192 {
            bail!("Для видео выберите область размером от 2×2 до 8192×8192 пикселей.");
        }
        Ok(match format {
            Format::Mp4 => [(self.width + 1) & !1, (self.height + 1) & !1],
            Format::Gif => [self.width, self.height],
        })
    }
}

#[derive(Debug)]
pub struct Outcome {
    pub path: PathBuf,
    pub warning: Option<String>,
}
pub enum Event {
    Started,
    Progress(Duration, bool),
    Audio(bool, bool, Option<String>),
    Finished(std::result::Result<Option<Outcome>, String>),
}
enum Command {
    Pause(bool),
    Move([i32; 2], [u32; 2]),
    Audio(bool, bool),
    Stop,
}

pub struct Session {
    sender: mpsc::Sender<Command>,
    receiver: mpsc::Receiver<Event>,
    worker: Option<JoinHandle<()>>,
    pub stopping: bool,
}
impl Session {
    pub fn start(
        region: Region,
        preferences: Preferences,
        directory: PathBuf,
        ctx: eframe::egui::Context,
        scene: Scene,
    ) -> Result<Self> {
        region.size(preferences.format)?;
        let (sender, commands) = mpsc::channel();
        let (events, receiver) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("video-recording".into())
            .spawn(move || {
                let result = run(
                    region,
                    preferences,
                    &directory,
                    commands,
                    &events,
                    &ctx,
                    scene,
                )
                .map_err(|e| format!("{e:#}"));
                let _ = events.send(Event::Finished(result));
                ctx.request_repaint();
            })?;
        Ok(Self {
            sender,
            receiver,
            worker: Some(worker),
            stopping: false,
        })
    }
    pub fn poll(&self) -> Option<Event> {
        self.receiver.try_recv().ok()
    }
    pub fn pause(&self, paused: bool) {
        let _ = self.sender.send(Command::Pause(paused));
    }
    pub fn move_to(&self, position: [i32; 2], crop: [u32; 2]) {
        let _ = self.sender.send(Command::Move(position, crop));
    }
    pub fn audio(&self, system: bool, microphone: bool) {
        let _ = self.sender.send(Command::Audio(system, microphone));
    }
    pub fn stop(&mut self) {
        if !self.stopping {
            self.stopping = true;
            let _ = self.sender.send(Command::Stop);
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[derive(Default)]
struct Clock {
    elapsed: Duration,
    running_since: Option<Instant>,
}
impl Clock {
    fn elapsed(&self, now: Instant) -> Duration {
        self.elapsed
            + self
                .running_since
                .map(|start| now.saturating_duration_since(start))
                .unwrap_or_default()
    }
    fn pause(&mut self, now: Instant) {
        self.elapsed = self.elapsed(now);
        self.running_since = None;
    }
    fn resume(&mut self, now: Instant) {
        if self.running_since.is_none() {
            self.running_since = Some(now);
        }
    }
}

static NEXT_FILE: AtomicU64 = AtomicU64::new(0);
struct Output {
    path: PathBuf,
    temporary: PathBuf,
    committed: bool,
}
impl Output {
    fn new(directory: &Path, format: Format) -> Result<Self> {
        fs::create_dir_all(directory).context("Не удалось создать папку видео")?;
        let time = unsafe { GetLocalTime() };
        for _ in 0..10_000 {
            let number = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
            let stem = format!(
                "FastShot-{:04}-{:02}-{:02}-{:02}{:02}{:02}-{:03}-{number}",
                time.wYear,
                time.wMonth,
                time.wDay,
                time.wHour,
                time.wMinute,
                time.wSecond,
                time.wMilliseconds
            );
            let path = directory.join(format!("{stem}.{}", format.extension()));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e).context("Не удалось создать файл записи"),
            }
            let temporary = directory.join(format!("{stem}.recording.{}", format.extension()));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
            {
                Ok(_) => {
                    return Ok(Self {
                        path,
                        temporary,
                        committed: false,
                    });
                }
                Err(e) => {
                    let _ = fs::remove_file(&path);
                    return Err(e.into());
                }
            }
        }
        bail!("Не удалось подобрать свободное имя записи")
    }
    fn commit(&mut self) -> Result<PathBuf> {
        // Replace only our own reserved, empty destination.
        fs::rename(&self.temporary, &self.path)
            .context("Не удалось завершить сохранение записи")?;
        self.committed = true;
        Ok(self.path.clone())
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_file(&self.temporary);
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn flush_audio(encoder: &mut encoder::Encoder, mixer: &mut audio::Mixer, until: u64) -> Result<()> {
    while mixer.cursor < until {
        let count = (until - mixer.cursor).min(480) as usize;
        let start = mixer.cursor;
        encoder.audio(&mixer.take(count), start)?;
    }
    Ok(())
}

fn run(
    mut region: Region,
    preferences: Preferences,
    directory: &Path,
    commands: mpsc::Receiver<Command>,
    events: &mpsc::Sender<Event>,
    ctx: &eframe::egui::Context,
    scene: Scene,
) -> Result<Option<Outcome>> {
    if matches!(commands.try_recv(), Ok(Command::Stop)) {
        return Ok(None);
    }
    let _com = ComApartment::new()?;
    let size = region.size(preferences.format)?;
    let sound = preferences.format == Format::Mp4;
    let mut system = if sound && preferences.system_audio {
        Some(audio::Capture::new(true, None).context("Системный звук недоступен")?)
    } else {
        None
    };
    let mut microphone = if sound && preferences.microphone {
        Some(
            audio::Capture::new(false, preferences.microphone_id.as_deref()).context(
                "Выбранный микрофон недоступен. Выберите устройство в настройках FastShot.",
            )?,
        )
    } else {
        None
    };
    // MP4 reserves its audio track even when both inputs start muted, so either
    // source can be enabled later without restarting the file or the encoder.
    let has_audio = sound;
    let mut output = Output::new(directory, preferences.format)?;
    let fps = preferences.format.fps();
    let mut encoder = encoder::Encoder::new(
        &output.temporary,
        preferences.format,
        size[0],
        size[1],
        fps,
        has_audio,
    )?;
    let mut capture = capture::DesktopFrames::new(region, size)?;
    let mut annotations = annotations::Renderer::new(scene);
    let mouse = preferences
        .highlight_clicks
        .then(mouse_input::MouseInput::new)
        .transpose()?;
    let mut mixer = audio::Mixer::default();
    let mut clock = Clock::default();
    let mut origin = audio::qpc_time()?;
    for source in [&mut system, &mut microphone].into_iter().flatten() {
        source.start()?;
    }
    clock.resume(Instant::now());
    let _ = events.send(Event::Started);
    ctx.request_repaint();
    let duration = 10_000_000 / fps as i64;
    let mut next_frame = Duration::ZERO;
    let mut video_end = 0_i64;
    let mut last_progress = Instant::now();
    let recording = (|| -> Result<()> {
        loop {
            let now = Instant::now();
            while let Ok(command) = commands.try_recv() {
                match command {
                    Command::Stop => return Ok(()),
                    Command::Move(position, crop) => {
                        capture.move_to(position);
                        [region.x, region.y] = position;
                        annotations.move_crop(crop);
                    }
                    Command::Audio(system_enabled, microphone_enabled) if sound => {
                        let at = (clock.elapsed(now).as_secs_f64() * audio::RATE as f64) as u64;
                        let mut errors = Vec::new();
                        for (index, (source, enabled, loopback, id)) in [
                            (&mut system, system_enabled, true, None),
                            (
                                &mut microphone,
                                microphone_enabled,
                                false,
                                preferences.microphone_id.as_deref(),
                            ),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            if enabled && source.is_none() {
                                let opened =
                                    audio::Capture::new(loopback, id).and_then(|mut capture| {
                                        if clock.running_since.is_some() {
                                            capture.start()?;
                                        }
                                        Ok(capture)
                                    });
                                match opened {
                                    Ok(capture) => *source = Some(capture),
                                    Err(error) => errors.push(format!(
                                        "{}: {error:#}",
                                        if loopback {
                                            "Системный звук"
                                        } else {
                                            "Микрофон"
                                        }
                                    )),
                                }
                            } else if !enabled && let Some(capture) = source.take() {
                                let _ = capture.poll(&mut mixer, index, origin);
                                drop(capture);
                                mixer.truncate_after(index, at);
                            }
                        }
                        let _ = events.send(Event::Audio(
                            system.is_some(),
                            microphone.is_some(),
                            (!errors.is_empty()).then(|| errors.join("\n")),
                        ));
                        ctx.request_repaint();
                    }
                    Command::Audio(_, _) => {}
                    Command::Pause(paused) if paused != clock.running_since.is_none() => {
                        if let Some(mouse) = &mouse {
                            mouse.pause(paused);
                        }
                        if paused {
                            for (index, source) in
                                [&mut system, &mut microphone].into_iter().enumerate()
                            {
                                if let Some(source) = source {
                                    source.poll(&mut mixer, index, origin)?;
                                    source.pause()?;
                                }
                            }
                            clock.pause(now);
                        } else {
                            origin =
                                audio::qpc_time()? - (clock.elapsed(now).as_nanos() / 100) as i64;
                            for source in [&mut system, &mut microphone].into_iter().flatten() {
                                source.start()?;
                            }
                            clock.resume(now);
                        }
                        let _ = events.send(Event::Progress(clock.elapsed(now), paused));
                        ctx.request_repaint();
                    }
                    Command::Pause(_) => {}
                }
            }
            if clock.running_since.is_some() {
                for (index, source) in [&system, &microphone].into_iter().enumerate() {
                    if let Some(source) = source {
                        source.poll(&mut mixer, index, origin)?;
                    }
                }
                let elapsed = clock.elapsed(now);
                if elapsed >= next_frame {
                    let time = (elapsed.as_nanos() / 100) as i64;
                    let frame = capture.frame(preferences.include_cursor, |frame| {
                        annotations.composite(frame, size[0]);
                        if let Some(mouse) = &mouse {
                            mouse.composite(frame, size[0], region);
                        }
                    })?;
                    encoder.video(frame, time, duration)?;
                    video_end = time + duration;
                    next_frame = elapsed + Duration::from_nanos(1_000_000_000 / fps as u64);
                }
                if has_audio {
                    // Leave room for packets which arrive after their capture timestamp.
                    let until = (elapsed.as_secs_f64() * audio::RATE as f64) as u64;
                    flush_audio(
                        &mut encoder,
                        &mut mixer,
                        until.saturating_sub(audio::RATE / 10),
                    )?;
                }
            }
            if last_progress.elapsed() >= Duration::from_millis(100) {
                let _ = events.send(Event::Progress(
                    clock.elapsed(Instant::now()),
                    clock.running_since.is_none(),
                ));
                ctx.request_repaint();
                last_progress = Instant::now();
            }
            thread::sleep(Duration::from_millis(5));
        }
    })();
    // Stop observing input before potentially slow encoder finalization.
    drop(mouse);
    if video_end == 0 {
        recording?;
        return Ok(None);
    }
    if has_audio {
        for (index, source) in [&system, &microphone].into_iter().enumerate() {
            if let Some(source) = source {
                let _ = source.poll(&mut mixer, index, origin);
            }
        }
        let until = (video_end as u64 * audio::RATE / 10_000_000).max(mixer.cursor);
        flush_audio(&mut encoder, &mut mixer, until)?;
    }
    encoder
        .finish()
        .context("Не удалось завершить запись файла")?;
    drop(encoder);
    let path = output.commit()?;
    Ok(Some(Outcome {
        path,
        warning: recording
            .err()
            .map(|e| format!("Запись остановлена: {e:#}")),
    }))
}

pub fn encoding_smoke_check(directory: &Path) -> Result<()> {
    fs::create_dir_all(directory)?;
    for format in [Format::Mp4, Format::Gif] {
        let path = directory.join(format!("synthetic.{}", format.extension()));
        let fps = 15;
        let mut encoder =
            encoder::Encoder::new(&path, format, 160, 96, fps, format == Format::Mp4)?;
        let mut mixer = audio::Mixer::default();
        for frame in 0..30 {
            let mut pixels = vec![0; 160 * 96 * 4];
            for y in 0..96 {
                for x in 0..160 {
                    let index = (y * 160 + x) * 4;
                    pixels[index..index + 4].copy_from_slice(if y < 48 {
                        &[10, 30, 230, 255]
                    } else {
                        &[230, 50, 10, 255]
                    });
                    if (x as i32 - frame * 4).abs() < 6 {
                        pixels[index..index + 4].copy_from_slice(&[20, 240, 20, 255]);
                    }
                }
            }
            let time = frame as i64 * 10_000_000 / fps as i64;
            encoder.video(&pixels, time, 10_000_000 / fps as i64)?;
            let start = frame as u64 * audio::RATE / fps as u64;
            let count = audio::RATE as usize / fps as usize;
            for (track, frequency) in [(0, 440.0), (1, 880.0)] {
                let mut samples = Vec::with_capacity(count * 2);
                for sample in 0..count {
                    let value = (((start + sample as u64) as f64 / audio::RATE as f64)
                        * std::f64::consts::TAU
                        * frequency)
                        .sin() as f32
                        * 0.2;
                    samples.extend_from_slice(&[value, value]);
                }
                mixer.push(track, start as i64, count, &samples)?;
            }
            encoder.audio(&mixer.take(count), start)?;
        }
        encoder.finish()?;
        println!("Recording encoder: {}", path.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recording_files_are_reserved_committed_and_cleaned_without_overwriting() {
        let directory = crate::settings::tests::directory("video-output");
        fs::create_dir_all(&directory).unwrap();
        let path;
        {
            let mut output = Output::new(&directory, Format::Mp4).unwrap();
            path = output.path.clone();
            fs::write(&output.temporary, b"finished recording").unwrap();
            assert_eq!(output.commit().unwrap(), path);
        }
        assert_eq!(fs::read(&path).unwrap(), b"finished recording");
        let unfinished;
        {
            let output = Output::new(&directory, Format::Gif).unwrap();
            unfinished = (output.path.clone(), output.temporary.clone());
            assert_ne!(output.path, path);
        }
        assert!(!unfinished.0.exists() && !unfinished.1.exists());
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        fs::remove_file(&path).unwrap();
        fs::remove_dir(&directory).unwrap();
    }
    #[test]
    fn recording_clock_excludes_pauses_and_region_padding_preserves_content() {
        let start = Instant::now();
        let mut clock = Clock::default();
        clock.resume(start);
        clock.pause(start + Duration::from_secs(2));
        clock.resume(start + Duration::from_secs(20));
        assert_eq!(
            clock.elapsed(start + Duration::from_secs(23)),
            Duration::from_secs(5)
        );
        let region = Region {
            x: -100,
            y: 20,
            width: 301,
            height: 201,
        };
        assert_eq!(region.size(Format::Mp4).unwrap(), [302, 202]);
        assert_eq!(region.size(Format::Gif).unwrap(), [301, 201]);
        assert!(Region { width: 0, ..region }.size(Format::Mp4).is_err());
        let preferences: Preferences = serde_json::from_str("{}").unwrap();
        assert!(preferences.system_audio && preferences.microphone && preferences.include_cursor);
        assert!(preferences.highlight_clicks);
    }
}
