//! Native destination-PC system audio loopback capture (WASAPI on Windows, stub on Unix).
//! All `unsafe` FFI calls are strictly isolated in `orbidesk-platform` with `// SAFETY:` comments.

use anyhow::Result;

#[derive(Debug, Clone)]
pub struct AudioChunk {
    pub sample_rate: u32,
    pub channels: u16,
    /// Interleaved little-endian signed 16-bit PCM bytes.
    pub pcm_i16_le: Vec<u8>,
}

pub trait AudioCapturer: Send {
    /// Read the next available loopback audio chunk, or `Ok(None)` if no frames are ready yet.
    fn next_chunk(&mut self) -> Result<Option<AudioChunk>>;
}

#[cfg(windows)]
mod imp {
    use super::{AudioCapturer, AudioChunk};
    use anyhow::{anyhow, Result};
    use std::ptr;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
        MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    const WAVE_FORMAT_PCM: u16 = 1;
    const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

    pub struct NativeAudioCapturer {
        client: Option<IAudioClient>,
        capture: Option<IAudioCaptureClient>,
        sample_rate: u32,
        channels: u16,
        bits_per_sample: u16,
        is_float: bool,
    }

    // SAFETY: `NativeAudioCapturer` is created and polled on a single dedicated blocking capture thread
    // after `CoInitializeEx(COINIT_MULTITHREADED)` (MTA).
    unsafe impl Send for NativeAudioCapturer {}

    impl Default for NativeAudioCapturer {
        fn default() -> Self {
            Self::new()
        }
    }

    impl NativeAudioCapturer {
        pub fn new() -> Self {
            Self {
                client: None,
                capture: None,
                sample_rate: 48_000,
                channels: 2,
                bits_per_sample: 32,
                is_float: true,
            }
        }

        fn ensure_init(&mut self) -> Result<()> {
            if self.capture.is_some() {
                return Ok(());
            }
            // SAFETY: Standard MTA COM initialization on the audio capture thread.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            // SAFETY: Creates the standard Windows MMDeviceEnumerator COM object.
            let enumerator: IMMDeviceEnumerator =
                unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
            // SAFETY: Queries the default playback device for loopback capture.
            let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole)? };
            // SAFETY: Activates IAudioClient on the valid IMMDevice.
            let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None)? };
            // SAFETY: Retrieves the system mix format; pointer is freed via `CoTaskMemFree` below.
            let fmt_ptr: *mut WAVEFORMATEX = unsafe { client.GetMixFormat()? };
            if fmt_ptr.is_null() {
                return Err(anyhow!("WASAPI GetMixFormat returned null"));
            }
            // SAFETY: `fmt_ptr` is non-null and points to a valid `WAVEFORMATEX` allocated by COM.
            let fmt = unsafe { *fmt_ptr };
            let sample_rate = fmt.nSamplesPerSec.max(8_000);
            let channels = fmt.nChannels.clamp(1, 2);
            let bits = fmt.wBitsPerSample;
            let is_float = fmt.wFormatTag == WAVE_FORMAT_IEEE_FLOAT
                || (fmt.wFormatTag == WAVE_FORMAT_EXTENSIBLE && bits == 32);

            // 50 ms buffer duration in 100-ns units
            let hns_buffer: i64 = 500_000;
            // SAFETY: Initializes shared-mode loopback stream with the system mix format.
            let init_res = unsafe {
                client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK,
                    hns_buffer,
                    0,
                    fmt_ptr,
                    None,
                )
            };
            // SAFETY: `fmt_ptr` was returned by `GetMixFormat` and must be freed with `CoTaskMemFree`.
            unsafe { CoTaskMemFree(Some(fmt_ptr as *const _)) };
            init_res?;

            // SAFETY: Retrieves the capture service from the initialized `IAudioClient`.
            let capture: IAudioCaptureClient = unsafe { client.GetService()? };
            // SAFETY: Starts the initialized WASAPI loopback stream.
            unsafe { client.Start()? };

            self.client = Some(client);
            self.capture = Some(capture);
            self.sample_rate = sample_rate;
            self.channels = channels;
            self.bits_per_sample = bits;
            self.is_float = is_float || fmt.wFormatTag != WAVE_FORMAT_PCM;
            Ok(())
        }
    }

    impl Drop for NativeAudioCapturer {
        fn drop(&mut self) {
            if let Some(c) = &self.client {
                // SAFETY: Stopping an active `IAudioClient` before releasing COM interface.
                let _ = unsafe { c.Stop() };
            }
        }
    }

    impl AudioCapturer for NativeAudioCapturer {
        fn next_chunk(&mut self) -> Result<Option<AudioChunk>> {
            self.ensure_init()?;
            let capture = self
                .capture
                .as_ref()
                .ok_or_else(|| anyhow!("WASAPI capture not initialized"))?;

            // SAFETY: Queries number of frames in the next available loopback packet.
            let pkt_len = unsafe { capture.GetNextPacketSize()? };
            if pkt_len == 0 {
                return Ok(None);
            }

            let mut pcm_out: Vec<u8> = Vec::with_capacity((pkt_len as usize) * (self.channels as usize) * 2);
            let mut remaining = pkt_len;

            while remaining > 0 {
                let mut data_ptr: *mut u8 = ptr::null_mut();
                let mut num_frames: u32 = 0;
                let mut flags: u32 = 0;
                // SAFETY: Acquires a read-only buffer slice owned by WASAPI until `ReleaseBuffer`.
                unsafe {
                    capture.GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)?;
                }

                let total_samples = (num_frames as usize) * (self.channels as usize);
                if (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0 || data_ptr.is_null() {
                    pcm_out.resize(pcm_out.len() + total_samples * 2, 0);
                } else if self.is_float && self.bits_per_sample == 32 {
                    // SAFETY: `data_ptr` holds `total_samples` f32 values for this packet.
                    let floats = unsafe {
                        std::slice::from_raw_parts(data_ptr as *const f32, total_samples)
                    };
                    for &s in floats {
                        let clamped = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                        pcm_out.extend_from_slice(&clamped.to_le_bytes());
                    }
                } else if self.bits_per_sample == 16 {
                    // SAFETY: `data_ptr` holds `total_samples * 2` bytes of i16 PCM.
                    let bytes = unsafe { std::slice::from_raw_parts(data_ptr, total_samples * 2) };
                    pcm_out.extend_from_slice(bytes);
                } else {
                    pcm_out.resize(pcm_out.len() + total_samples * 2, 0);
                }

                // SAFETY: Releases the exact `num_frames` acquired by `GetBuffer`.
                unsafe { capture.ReleaseBuffer(num_frames)? };
                // SAFETY: Checks if another packet is already queued.
                remaining = unsafe { capture.GetNextPacketSize()? };
            }

            if pcm_out.is_empty() {
                return Ok(None);
            }
            Ok(Some(AudioChunk {
                sample_rate: self.sample_rate,
                channels: self.channels,
                pcm_i16_le: pcm_out,
            }))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{AudioCapturer, AudioChunk};
    use anyhow::Result;

    #[derive(Default)]
    pub struct NativeAudioCapturer;

    impl NativeAudioCapturer {
        pub fn new() -> Self {
            Self
        }
    }

    impl AudioCapturer for NativeAudioCapturer {
        fn next_chunk(&mut self) -> Result<Option<AudioChunk>> {
            Ok(None)
        }
    }
}

pub use imp::NativeAudioCapturer;
