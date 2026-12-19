use crate::RecordingConfig;
use std::collections::VecDeque;
use windows::{
    Win32::{
        Media::{Audio::*, MediaFoundation::*},
        System::Com::*,
    },
    core::{HSTRING, Result},
};

struct Input {
    client: IAudioClient,
    reader: IAudioCaptureClient,
    queue: VecDeque<i16>,
}
impl Drop for Input {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}
impl Input {
    fn new(loopback: bool) -> Result<Self> {
        Self::open(loopback).map_err(|err| {
            let source = if loopback { "system audio" } else { "microphone" };
            windows::core::Error::new(err.code(), format!(
                "Cannot initialize {source}. Check the default device and permissions, or disable {source} in recording settings and retry. {err}"
            ))
        })
    }
    fn open(loopback: bool) -> Result<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices
                .GetDefaultAudioEndpoint(if loopback { eRender } else { eCapture }, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
                | if loopback {
                    AUDCLNT_STREAMFLAGS_LOOPBACK
                } else {
                    0
                };
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 10_000_000, 0, &pcm(), None)?;
            let reader = client.GetService()?;
            client.Start()?;
            Ok(Self {
                client,
                reader,
                queue: VecDeque::new(),
            })
        }
    }
    fn read(&mut self, origin: i64, written: i64) -> Result<()> {
        unsafe {
            while self.reader.GetNextPacketSize()? > 0 {
                let (mut ptr, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                let mut stamp = 0;
                self.reader
                    .GetBuffer(&mut ptr, &mut frames, &mut flags, None, Some(&mut stamp))?;
                let n = frames as usize * 2;
                if flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 == 0 && n > 0 {
                    let data = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                        None
                    } else {
                        Some(std::slice::from_raw_parts(ptr.cast::<i16>(), n))
                    };
                    let packet =
                        ((i128::from(stamp) - i128::from(origin)) * 48000 / 10_000_000) as i64;
                    super::recording_data::append_packet(
                        &mut self.queue,
                        written,
                        packet,
                        frames as usize,
                        data,
                    );
                }
                self.reader.ReleaseBuffer(frames)?;
            }
            Ok(())
        }
    }
}
fn pcm() -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: 1,
        nChannels: 2,
        nSamplesPerSec: 48000,
        nAvgBytesPerSec: 192000,
        nBlockAlign: 4,
        wBitsPerSample: 16,
        cbSize: 0,
    }
}
pub(super) struct Mp4 {
    writer: IMFSinkWriter,
    video: u32,
    audio: Option<u32>,
    inputs: Vec<Input>,
    samples: i64,
    pub origin: i64,
    end: i64,
}
impl Mp4 {
    pub fn new(c: &RecordingConfig, (w, h): (u32, u32)) -> Result<Self> {
        unsafe {
            let writer =
                MFCreateSinkWriterFromURL(&HSTRING::from(c.output_path.as_os_str()), None, None)?;
            let video_type = |sub| -> Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                t.SetGUID(&MF_MT_SUBTYPE, &sub)?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, (w as u64) << 32 | h as u64)?;
                t.SetUINT64(&MF_MT_FRAME_RATE, (c.fps as u64) << 32 | 1)?;
                t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1)?;
                t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                Ok(t)
            };
            let out = video_type(match c.mp4.codec {
                schim_core::recording::Codec::H264 => MFVideoFormat_H264,
                _ => MFVideoFormat_HEVC,
            })?;
            let rate = c.mp4.quality.bitrate((w, h), c.fps);
            out.SetUINT32(&MF_MT_AVG_BITRATE, if rate == 0 { 8_000_000 } else { rate })?;
            let video = writer.AddStream(&out)?;
            let rgb = video_type(MFVideoFormat_RGB32)?;
            rgb.SetUINT32(&MF_MT_DEFAULT_STRIDE, w * 4)?;
            writer.SetInputMediaType(video, &rgb, None)?;
            let mut inputs = vec![];
            let audio = if c.capture_system_audio || c.capture_microphone {
                let a = MFCreateMediaType()?;
                a.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                a.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
                a.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                a.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48000)?;
                a.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                a.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16000)?;
                let idx = writer.AddStream(&a)?;
                let input = MFCreateMediaType()?;
                MFInitMediaTypeFromWaveFormatEx(
                    &input,
                    &pcm(),
                    std::mem::size_of::<WAVEFORMATEX>() as u32,
                )?;
                writer.SetInputMediaType(idx, &input, None)?;
                Some(idx)
            } else {
                None
            };
            writer.BeginWriting()?;
            if c.capture_system_audio {
                inputs.push(Input::new(true)?)
            }
            if c.capture_microphone {
                inputs.push(Input::new(false)?)
            }
            Ok(Self {
                writer,
                video,
                audio,
                inputs,
                samples: 0,
                origin: 0,
                end: 0,
            })
        }
    }
    fn write(&self, idx: u32, data: &[u8], time: i64, len: i64) -> Result<()> {
        unsafe {
            let buffer = MFCreateMemoryBuffer(data.len() as u32)?;
            let mut p = std::ptr::null_mut();
            buffer.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(data.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(time)?;
            sample.SetSampleDuration(len)?;
            self.writer.WriteSample(idx, &sample)
        }
    }
    pub fn frame(&mut self, data: &[u8], t: i64, len: i64) -> Result<()> {
        self.write(self.video, data, t, len)?;
        self.end = t + len;
        // Allow 50 ms for WASAPI to deliver the last packet of a video frame.
        self.flush(self.end - 500_000)
    }
    fn flush(&mut self, until: i64) -> Result<()> {
        if let Some(idx) = self.audio {
            for input in &mut self.inputs {
                input.read(self.origin, self.samples)?;
            }
            let end = until * 48000 / 10_000_000;
            if end <= self.samples {
                return Ok(());
            }
            let mut bytes = Vec::new();
            for _ in 0..(end - self.samples) * 2 {
                let mut v = 0i16;
                for input in &mut self.inputs {
                    v = v.saturating_add(input.queue.pop_front().unwrap_or_default());
                }
                bytes.extend(v.to_le_bytes());
            }
            let tick = |s: i64| s * 10_000_000 / 48000;
            self.write(
                idx,
                &bytes,
                tick(self.samples),
                tick(end) - tick(self.samples),
            )?;
            self.samples = end;
        }
        Ok(())
    }
    pub fn pause(&mut self, paused: bool, at: i64, now: i64) -> Result<()> {
        if paused {
            for i in &self.inputs {
                unsafe {
                    i.client.Stop()?;
                }
            }
            self.flush(at)?;
            for i in &mut self.inputs {
                unsafe {
                    i.client.Reset()?;
                }
                i.queue.clear();
            }
        } else {
            self.origin = now - at;
            for i in &self.inputs {
                unsafe {
                    i.client.Start()?;
                }
            }
        }
        Ok(())
    }
    pub fn finish(mut self) -> Result<()> {
        self.flush(self.end)?;
        unsafe { self.writer.Finalize() }
    }
}
