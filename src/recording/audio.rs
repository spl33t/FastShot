use super::ComApartment;
use anyhow::{Context, Result, bail};
use std::{collections::VecDeque, slice};
use windows::{
    Win32::{
        Foundation::PROPERTYKEY,
        Media::Audio::*,
        System::{
            Com::{
                CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ,
                StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
            },
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
        },
    },
    core::{GUID, HSTRING},
};

pub const RATE: u64 = 48_000;
pub const CHANNELS: usize = 2;

#[derive(Clone, Debug)]
pub struct Microphone {
    pub id: String,
    pub name: String,
}

pub fn microphones() -> Result<Vec<Microphone>> {
    let _com = ComApartment::new()?;
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices = enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        let key = PROPERTYKEY {
            fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
            pid: 14,
        };
        let mut result = Vec::new();
        for index in 0..devices.GetCount()? {
            let device = devices.Item(index)?;
            let raw_id = device.GetId()?;
            let id = raw_id.to_string();
            CoTaskMemFree(Some(raw_id.0.cast()));
            let id = id?;
            let store = device.OpenPropertyStore(STGM_READ)?;
            let mut value = store.GetValue(&key)?;
            let raw_name = PropVariantToStringAlloc(&value);
            let _ = PropVariantClear(&mut value);
            let raw_name = raw_name?;
            let name = raw_name.to_string();
            CoTaskMemFree(Some(raw_name.0.cast()));
            result.push(Microphone { id, name: name? });
        }
        Ok(result)
    }
}

pub fn qpc_time() -> Result<i64> {
    unsafe {
        let mut counter = 0;
        let mut frequency = 0;
        QueryPerformanceCounter(&mut counter)?;
        QueryPerformanceFrequency(&mut frequency)?;
        Ok((counter as i128 * 10_000_000 / frequency as i128) as i64)
    }
}

pub struct Capture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    running: bool,
}

impl Capture {
    pub fn new(loopback: bool, microphone: Option<&str>) -> Result<Self> {
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = if loopback {
                enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?
            } else if let Some(id) = microphone {
                enumerator.GetDevice(&HSTRING::from(id))?
            } else {
                enumerator.GetDefaultAudioEndpoint(eCapture, eConsole)?
            };
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = WAVEFORMATEX {
                wFormatTag: 3,
                nChannels: CHANNELS as u16,
                nSamplesPerSec: RATE as u32,
                nAvgBytesPerSec: RATE as u32 * 8,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
                    | if loopback { AUDCLNT_STREAMFLAGS_LOOPBACK } else { 0 },
                5_000_000, 0, &format, None,
            ).context("Не удалось открыть источник звука. Проверьте устройство и разрешение на микрофон в Windows.")?;
            let capture = client.GetService()?;
            Ok(Self {
                client,
                capture,
                running: false,
            })
        }
    }

    pub fn start(&mut self) -> Result<()> {
        unsafe {
            self.client.Start()?;
        }
        self.running = true;
        Ok(())
    }

    pub fn pause(&mut self) -> Result<()> {
        unsafe {
            self.client.Stop()?;
            self.client.Reset()?;
        }
        self.running = false;
        Ok(())
    }

    pub fn poll(&self, mixer: &mut Mixer, track: usize, origin: i64) -> Result<()> {
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0;
                let mut flags = 0;
                let mut timestamp = 0;
                self.capture.GetBuffer(
                    &mut data,
                    &mut frames,
                    &mut flags,
                    None,
                    Some(&mut timestamp),
                )?;
                let timestamp = if flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 {
                    qpc_time()? - frames as i64 * 10_000_000 / RATE as i64
                } else {
                    timestamp as i64
                };
                let start =
                    ((timestamp as i128 - origin as i128) * RATE as i128 / 10_000_000) as i64;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null();
                let samples = if silent {
                    &[][..]
                } else {
                    slice::from_raw_parts(data.cast::<f32>(), frames as usize * CHANNELS)
                };
                let result = mixer.push(track, start, frames as usize, samples);
                let released = self.capture.ReleaseBuffer(frames);
                result?;
                released?;
            }
        }
        Ok(())
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        if self.running {
            unsafe {
                let _ = self.client.Stop();
            }
        }
    }
}

#[derive(Default)]
struct Track {
    samples: VecDeque<[f32; 2]>,
}

#[derive(Default)]
pub struct Mixer {
    tracks: [Track; 2],
    pub cursor: u64,
}

impl Mixer {
    pub fn truncate_after(&mut self, track: usize, at: u64) {
        self.tracks[track]
            .samples
            .truncate(at.saturating_sub(self.cursor) as usize);
    }

    pub fn push(&mut self, track: usize, start: i64, frames: usize, samples: &[f32]) -> Result<()> {
        let skipped = (self.cursor as i64 - start).max(0) as usize;
        if skipped >= frames {
            return Ok(());
        }
        let start = (start + skipped as i64) as u64;
        let offset = (start - self.cursor) as usize;
        if offset + frames - skipped > RATE as usize * 3 {
            bail!(
                "Звуковое устройство потеряло синхронизацию. Остановите запись и проверьте устройство."
            );
        }
        let queue = &mut self.tracks[track].samples;
        if queue.len() < offset + frames - skipped {
            queue.resize(offset + frames - skipped, [0.0; 2]);
        }
        for index in skipped..frames {
            let sample = if samples.is_empty() {
                [0.0; 2]
            } else {
                [samples[index * 2], samples[index * 2 + 1]]
            };
            queue[offset + index - skipped] = sample;
        }
        Ok(())
    }

    pub fn take(&mut self, frames: usize) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(frames * CHANNELS * 2);
        for _ in 0..frames {
            let a = self.tracks[0].samples.pop_front().unwrap_or_default();
            let b = self.tracks[1].samples.pop_front().unwrap_or_default();
            for channel in 0..2 {
                let mixed = a[channel] + b[channel];
                let mixed = if mixed.is_finite() {
                    mixed.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                bytes.extend_from_slice(&((mixed * i16::MAX as f32).round() as i16).to_le_bytes());
            }
        }
        self.cursor += frames as u64;
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn muting_one_source_cuts_its_future_packets_without_erasing_the_other_track() {
        let mut mixer = Mixer::default();
        mixer.push(0, 0, 8, &[0.25; 16]).unwrap();
        mixer.push(1, 0, 8, &[0.5; 16]).unwrap();
        mixer.take(2);
        mixer.truncate_after(0, 4);
        let samples: Vec<_> = mixer
            .take(6)
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| i16::from_le_bytes(*p))
            .collect();
        assert_eq!(
            samples,
            [
                24575, 24575, 24575, 24575, 16384, 16384, 16384, 16384, 16384, 16384, 16384, 16384
            ]
        );
        mixer.push(0, 8, 2, &[0.25; 4]).unwrap();
        let bytes = mixer.take(2);
        assert_eq!(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| i16::from_le_bytes(*p))
                .collect::<Vec<_>>(),
            [8192; 4]
        );
    }

    #[test]
    fn mixer_aligns_both_sources_keeps_silence_and_clamps_overload() {
        let mut mixer = Mixer::default();
        mixer.push(0, 0, 2, &[0.5, -0.5, 0.8, -0.8]).unwrap();
        mixer.push(1, 1, 2, &[0.8, -0.8, 0.25, -0.25]).unwrap();
        let bytes = mixer.take(4);
        let samples: Vec<_> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        assert_eq!(
            samples,
            vec![16384, -16384, 32767, -32767, 8192, -8192, 0, 0]
        );
        mixer.push(0, 2, 3, &[1.0; 6]).unwrap();
        assert_eq!(mixer.take(1), [255, 127, 255, 127]);
        assert!(mixer.push(0, RATE as i64 * 10, 1, &[0.0; 2]).is_err());
    }
}
