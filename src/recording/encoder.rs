use super::{ComApartment, Format, audio};
use anyhow::{Context, Result};
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};
use windows::{Win32::Media::MediaFoundation::*, core::HSTRING};

struct MediaRuntime;
impl MediaRuntime {
    fn new() -> Result<Self> {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        }
        Ok(Self)
    }
}
impl Drop for MediaRuntime {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}

pub struct Mp4 {
    writer: IMFSinkWriter,
    video: u32,
    audio: Option<u32>,
    _runtime: MediaRuntime,
    _com: ComApartment,
}

impl Mp4 {
    pub fn new(path: &Path, width: u32, height: u32, fps: u32, audio: bool) -> Result<Self> {
        let com = ComApartment::new()?;
        let runtime = MediaRuntime::new()?;
        unsafe {
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 2)?;
            let attributes = attributes.unwrap();
            attributes.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
            let writer =
                MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attributes)?;
            let output = MFCreateMediaType()?;
            output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            output.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            output.SetUINT32(
                &MF_MT_AVG_BITRATE,
                (width as u64 * height as u64 * fps as u64 / 5).clamp(800_000, 30_000_000) as u32,
            )?;
            output.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            output.SetUINT64(&MF_MT_FRAME_SIZE, (width as u64) << 32 | height as u64)?;
            output.SetUINT64(&MF_MT_FRAME_RATE, (fps as u64) << 32 | 1)?;
            output.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1_u64 << 32 | 1)?;
            let video = writer.AddStream(&output)?;
            let input = MFCreateMediaType()?;
            output.CopyAllItems(&input)?;
            input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, width * 4)?;
            writer.SetInputMediaType(video, &input, None)?;
            let audio = if audio {
                let output = MFCreateMediaType()?;
                output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                output.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
                output.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                output.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, audio::RATE as u32)?;
                output.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                output.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
                let stream = writer.AddStream(&output)?;
                let input = MFCreateMediaType()?;
                input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                input.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
                input.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                input.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, audio::RATE as u32)?;
                input.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
                input.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, audio::RATE as u32 * 4)?;
                writer.SetInputMediaType(stream, &input, None)?;
                Some(stream)
            } else {
                None
            };
            writer
                .BeginWriting()
                .context("Не удалось запустить кодировщик MP4 в Windows")?;
            Ok(Self {
                writer,
                video,
                audio,
                _runtime: runtime,
                _com: com,
            })
        }
    }

    fn sample(&self, stream: u32, bytes: &[u8], time: i64, duration: i64) -> Result<()> {
        unsafe {
            let buffer = MFCreateMemoryBuffer(bytes.len().try_into()?)?;
            let mut data = std::ptr::null_mut();
            buffer.Lock(&mut data, None, None)?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(bytes.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(time)?;
            sample.SetSampleDuration(duration)?;
            self.writer.WriteSample(stream, &sample)?;
        }
        Ok(())
    }

    pub fn video(&mut self, bgra: &[u8], time: i64, duration: i64) -> Result<()> {
        self.sample(self.video, bgra, time, duration)
    }
    pub fn audio(&mut self, pcm: &[u8], start: u64) -> Result<()> {
        if let Some(stream) = self.audio {
            self.sample(
                stream,
                pcm,
                (start * 10_000_000 / audio::RATE) as i64,
                (pcm.len() as u64 / 4 * 10_000_000 / audio::RATE) as i64,
            )?;
        }
        Ok(())
    }
    pub fn finish(&mut self) -> Result<()> {
        unsafe {
            self.writer.Finalize()?;
        }
        Ok(())
    }
}

pub struct Gif {
    writer: Option<gif::Encoder<BufWriter<File>>>,
    size: [u16; 2],
    pending: Option<(Vec<u8>, i64, i64)>,
    remainder: i64,
}
impl Gif {
    fn write(&mut self, mut rgba: Vec<u8>, duration: i64) -> Result<()> {
        let mut frame = gif::Frame::from_rgba_speed(self.size[0], self.size[1], &mut rgba, 10);
        let duration = duration + self.remainder;
        frame.delay = (duration / 100_000).clamp(1, u16::MAX as i64) as u16;
        self.remainder = duration % 100_000;
        self.writer.as_mut().unwrap().write_frame(&frame)?;
        Ok(())
    }
    fn video(&mut self, bgra: &[u8], time: i64, duration: i64) -> Result<()> {
        let mut rgba = bgra.to_vec();
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        if let Some((previous, start, _)) = self.pending.replace((rgba, time, duration)) {
            self.write(previous, time - start)?;
        }
        Ok(())
    }
    fn finish(&mut self) -> Result<()> {
        if let Some((rgba, _, duration)) = self.pending.take() {
            self.write(rgba, duration)?;
        }
        if let Some(encoder) = self.writer.take() {
            encoder.into_inner()?.flush()?;
        }
        Ok(())
    }
}

pub enum Encoder {
    Mp4(Mp4),
    Gif(Gif),
}
impl Encoder {
    pub fn new(
        path: &Path,
        format: Format,
        width: u32,
        height: u32,
        fps: u32,
        audio: bool,
    ) -> Result<Self> {
        Ok(match format {
            Format::Mp4 => Self::Mp4(Mp4::new(path, width, height, fps, audio)?),
            Format::Gif => {
                let mut writer = gif::Encoder::new(
                    BufWriter::new(File::create(path)?),
                    width as u16,
                    height as u16,
                    &[],
                )?;
                writer.set_repeat(gif::Repeat::Infinite)?;
                Self::Gif(Gif {
                    writer: Some(writer),
                    size: [width as u16, height as u16],
                    pending: None,
                    remainder: 0,
                })
            }
        })
    }
    pub fn video(&mut self, bgra: &[u8], time: i64, duration: i64) -> Result<()> {
        match self {
            Self::Mp4(encoder) => encoder.video(bgra, time, duration),
            Self::Gif(encoder) => encoder.video(bgra, time, duration),
        }
    }
    pub fn audio(&mut self, pcm: &[u8], start: u64) -> Result<()> {
        if let Self::Mp4(encoder) = self {
            encoder.audio(pcm, start)?;
        }
        Ok(())
    }
    pub fn finish(&mut self) -> Result<()> {
        match self {
            Self::Mp4(encoder) => encoder.finish(),
            Self::Gif(encoder) => encoder.finish(),
        }
    }
}
