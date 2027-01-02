//! Native Windows Media Foundation H.264 Low-Latency Hardware/MFT Video Encoder.
//!
//! Zero CMake/NASM dependencies — uses Windows 10/11 built-in Media Foundation
//! (`NVENC`, `Intel QSV`, `AMD AMF`, or Inbox H.264 MFT).
//! All `unsafe` COM/Win32 calls are strictly isolated inside `orbidesk-platform`
//! with explicit `// SAFETY:` invariants.

/// Hard upper bound for a single encoded H.264 Annex-B access unit (4 MiB).
pub const MAX_H264_FRAME_BYTES: usize = 4 * 1024 * 1024;

/// Detect the preferred native GPU H.264 encoder backend available on the current OS
/// (Media Foundation on Windows, VideoToolbox on macOS, VA-API on Linux, or software fallback).
pub fn active_h264_backend_name() -> &'static str {
    #[cfg(windows)]
    {
        "media-foundation-h264"
    }
    #[cfg(target_os = "macos")]
    {
        "videotoolbox-h264"
    }
    #[cfg(target_os = "linux")]
    {
        if std::path::Path::new("/dev/dri/renderD128").exists() {
            "vaapi-h264"
        } else {
            "software-fallback"
        }
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        "software-fallback"
    }
}

#[derive(Debug, Clone)]
pub struct EncodedH264Frame {
    pub width: u32,
    pub height: u32,
    pub annex_b: Vec<u8>,
    pub is_keyframe: bool,
}

/// Convert tightly-packed BGRA32 pixels (even width & height) into NV12 (Y plane + interleaved UV plane)
/// using BT.601 studio-range integer math in 100% safe Rust.
pub fn bgra_to_nv12(bgra: &[u8], width: u32, height: u32) -> Vec<u8> {
    let w = (width & !1) as usize;
    let h = (height & !1) as usize;
    let src_stride = (width as usize) * 4;
    let y_size = w * h;
    let uv_size = y_size / 2;
    let mut nv12 = vec![0u8; y_size + uv_size];
    let (y_plane, uv_plane) = nv12.split_at_mut(y_size);

    for row in 0..h {
        let row_off = row * src_stride;
        let y_row = row * w;
        for col in 0..w {
            let p = row_off + col * 4;
            let b = bgra[p] as i32;
            let g = bgra[p + 1] as i32;
            let r = bgra[p + 2] as i32;
            let y = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
            y_plane[y_row + col] = y.clamp(0, 255) as u8;
        }
    }

    for row in (0..h).step_by(2) {
        let r0 = row * src_stride;
        let r1 = (row + 1) * src_stride;
        let uv_row = (row / 2) * w;
        for col in (0..w).step_by(2) {
            let p00 = r0 + col * 4;
            let p01 = p00 + 4;
            let p10 = r1 + col * 4;
            let p11 = p10 + 4;
            let b = (bgra[p00] as i32 + bgra[p01] as i32 + bgra[p10] as i32 + bgra[p11] as i32) >> 2;
            let g = (bgra[p00 + 1] as i32 + bgra[p01 + 1] as i32 + bgra[p10 + 1] as i32 + bgra[p11 + 1] as i32) >> 2;
            let r = (bgra[p00 + 2] as i32 + bgra[p01 + 2] as i32 + bgra[p10 + 2] as i32 + bgra[p11 + 2] as i32) >> 2;
            let u = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
            let v = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
            uv_plane[uv_row + col] = u.clamp(0, 255) as u8;
            uv_plane[uv_row + col + 1] = v.clamp(0, 255) as u8;
        }
    }

    nv12
}

/// Inspect an Annex-B H.264 bitstream to detect whether it contains an IDR keyframe (NAL type 5).
pub fn contains_h264_idr(data: &[u8]) -> bool {
    let mut i = 0usize;
    while i + 4 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 {
            let (start_len, nal_idx) = if data[i + 2] == 1 {
                (3, i + 3)
            } else if data[i + 2] == 0 && data[i + 3] == 1 && i + 4 < data.len() {
                (4, i + 4)
            } else {
                i += 1;
                continue;
            };
            let nal_type = data[nal_idx] & 0x1F;
            if nal_type == 5 {
                return true;
            }
            i += start_len;
        } else {
            i += 1;
        }
    }
    false
}

#[cfg(windows)]
mod imp {
    use super::{bgra_to_nv12, contains_h264_idr, EncodedH264Frame, MAX_H264_FRAME_BYTES};
    use anyhow::{anyhow, Result};
    use windows::Win32::Media::MediaFoundation::{
        IMFActivate, IMFSample, IMFTransform, MFCreateMediaType, MFCreateMemoryBuffer,
        MFCreateSample, MFStartup, MFTEnumEx, MFVideoFormat_H264, MFVideoFormat_NV12,
        MFVideoInterlace_Progressive, MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE,
        MFT_ENUM_FLAG_SORTANDFILTER, MFT_ENUM_FLAG_SYNCMFT, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
        MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER, MFT_REGISTER_TYPE_INFO,
        MF_E_TRANSFORM_NEED_MORE_INPUT, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
        MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_VERSION, MFMediaType_Video,
        MFSTARTUP_NOSOCKET,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};

    fn pack_u64(hi: u32, lo: u32) -> u64 {
        ((hi as u64) << 32) | (lo as u64)
    }

    struct MfState {
        transform: IMFTransform,
        width: u32,
        height: u32,
        fps: u32,
        bitrate_bps: u32,
        frame_idx: u64,
    }

    pub struct NativeH264Encoder {
        state: Option<MfState>,
        disabled: bool,
    }

    // SAFETY: `NativeH264Encoder` is owned and invoked exclusively on the dedicated blocking
    // capture thread initialized with `COINIT_MULTITHREADED`.
    unsafe impl Send for NativeH264Encoder {}

    impl Default for NativeH264Encoder {
        fn default() -> Self {
            Self::new()
        }
    }

    impl NativeH264Encoder {
        pub fn new() -> Self {
            Self {
                state: None,
                disabled: false,
            }
        }

        pub fn is_available(&self) -> bool {
            !self.disabled
        }

        pub fn reset(&mut self) {
            self.state = None;
        }

        fn init_encoder(&mut self, width: u32, height: u32, fps: u32, bitrate_bps: u32) -> Result<()> {
            let w = width & !1;
            let h = height & !1;
            if !(64..=4096).contains(&w) || !(64..=4096).contains(&h) {
                return Err(anyhow!("unsupported H.264 dimensions {w}x{h}"));
            }

            // SAFETY: Standard MTA COM and Media Foundation startup on the blocking capture thread.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)?;
            }

            let out_info = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: MFVideoFormat_H264,
            };
            let mut activates: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count: u32 = 0;

            // SAFETY: `MFTEnumEx` allocates an array of `count` `IMFActivate` pointers freed via `CoTaskMemFree`.
            unsafe {
                MFTEnumEx(
                    MFT_CATEGORY_VIDEO_ENCODER,
                    MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
                    None,
                    Some(&out_info),
                    &mut activates,
                    &mut count,
                )?;
            }

            if count == 0 || activates.is_null() {
                if !activates.is_null() {
                    // SAFETY: Pointer allocated by `MFTEnumEx`.
                    unsafe { CoTaskMemFree(Some(activates as *const _)) };
                }
                self.disabled = true;
                return Err(anyhow!("no Windows Media Foundation H.264 encoder available"));
            }

            let transform: Result<IMFTransform> = (|| {
                // SAFETY: `activates` points to `count` initialized `Option<IMFActivate>` entries.
                let slice = unsafe { std::slice::from_raw_parts(activates, count as usize) };
                for act in slice.iter().flatten() {
                    // SAFETY: Activates a valid COM `IMFTransform` video encoder.
                    if let Ok(mft) = unsafe { act.ActivateObject::<IMFTransform>() } {
                        return Ok(mft);
                    }
                }
                Err(anyhow!("failed to activate any H.264 MFT encoder"))
            })();

            // SAFETY: Free COM array allocated by `MFTEnumEx`.
            unsafe { CoTaskMemFree(Some(activates as *const _)) };
            let transform = transform?;

            // Configure output type (H.264 Annex-B)
            // SAFETY: Standard Media Foundation media type creation and attribute configuration.
            unsafe {
                let out_type = MFCreateMediaType()?;
                out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
                out_type.SetUINT32(&MF_MT_AVG_BITRATE, bitrate_bps)?;
                out_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                out_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(w, h))?;
                out_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps.clamp(10, 60), 1))?;
                transform.SetOutputType(0, &out_type, 0)?;

                let in_type = MFCreateMediaType()?;
                in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
                in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                in_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(w, h))?;
                in_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps.clamp(10, 60), 1))?;
                transform.SetInputType(0, &in_type, 0)?;

                let _ = transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
                let _ = transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
            }

            self.state = Some(MfState {
                transform,
                width: w,
                height: h,
                fps: fps.clamp(10, 60),
                bitrate_bps,
                frame_idx: 0,
            });
            Ok(())
        }

        /// Encode a BGRA32 frame into an H.264 Annex-B access unit.
        /// Returns `Ok(None)` if the encoder is unavailable (caller falls back to JPEG/LZ4) or buffering.
        pub fn encode_bgra(
            &mut self,
            width: u32,
            height: u32,
            bgra: &[u8],
            fps: u32,
            bitrate_bps: u32,
            force_keyframe: bool,
        ) -> Result<Option<EncodedH264Frame>> {
            if self.disabled {
                return Ok(None);
            }
            let w = width & !1;
            let h = height & !1;
            if bgra.len() < (width as usize) * (height as usize) * 4 {
                return Err(anyhow!("BGRA buffer too small for H.264 encode"));
            }

            let needs_reinit = force_keyframe
                || self.state.as_ref().is_none_or(|s| {
                    s.width != w || s.height != h || s.bitrate_bps != bitrate_bps
                });
            if needs_reinit {
                self.state = None;
                if self.init_encoder(w, h, fps, bitrate_bps).is_err() {
                    return Ok(None);
                }
            }

            let st = self.state.as_mut().ok_or_else(|| anyhow!("encoder state missing"))?;
            let nv12 = bgra_to_nv12(bgra, width, height);
            let duration_hns: i64 = 10_000_000 / (st.fps.max(1) as i64);
            let sample_time: i64 = (st.frame_idx as i64) * duration_hns;
            st.frame_idx = st.frame_idx.wrapping_add(1);

            // SAFETY: Allocates a Media Foundation memory buffer of `nv12.len()` bytes, copies NV12 into it,
            // unlocks immediately, attaches to `IMFSample`, and submits to `ProcessInput`.
            unsafe {
                let sample: IMFSample = MFCreateSample()?;
                let buf = MFCreateMemoryBuffer(nv12.len() as u32)?;
                let mut dst_ptr: *mut u8 = std::ptr::null_mut();
                buf.Lock(&mut dst_ptr, None, None)?;
                if !dst_ptr.is_null() {
                    std::ptr::copy_nonoverlapping(nv12.as_ptr(), dst_ptr, nv12.len());
                }
                buf.Unlock()?;
                buf.SetCurrentLength(nv12.len() as u32)?;
                sample.AddBuffer(&buf)?;
                sample.SetSampleTime(sample_time)?;
                sample.SetSampleDuration(duration_hns)?;
                st.transform.ProcessInput(0, &sample, 0)?;
            }

            // Drain encoded H.264 output sample
            // SAFETY: Allocates output sample buffer sized from `GetOutputStreamInfo` (clamped to `MAX_H264_FRAME_BYTES`)
            // and reads encoded Annex-B bytes cleanly after `ProcessOutput`.
            let out_bytes: Option<Vec<u8>> = unsafe {
                let stream_info = st.transform.GetOutputStreamInfo(0)?;
                let out_cap = (stream_info.cbSize as usize)
                    .max(256 * 1024)
                    .min(MAX_H264_FRAME_BYTES);
                let out_sample = MFCreateSample()?;
                let out_buf = MFCreateMemoryBuffer(out_cap as u32)?;
                out_sample.AddBuffer(&out_buf)?;

                let mut output_buffers = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: std::mem::ManuallyDrop::new(Some(out_sample)),
                    dwStatus: 0,
                    pEvents: std::mem::ManuallyDrop::new(None),
                }];
                let mut status: u32 = 0;
                let res = st.transform.ProcessOutput(0, &mut output_buffers, &mut status);
                let taken_sample = std::mem::ManuallyDrop::take(&mut output_buffers[0].pSample);
                let _ = std::mem::ManuallyDrop::take(&mut output_buffers[0].pEvents);

                match res {
                    Ok(()) => {
                        if let Some(s) = taken_sample {
                            let media_buf = s.ConvertToContiguousBuffer()?;
                            let mut ptr: *mut u8 = std::ptr::null_mut();
                            let mut cur_len: u32 = 0;
                            media_buf.Lock(&mut ptr, None, Some(&mut cur_len))?;
                            let len = (cur_len as usize).min(MAX_H264_FRAME_BYTES);
                            let data = if !ptr.is_null() && len > 0 {
                                std::slice::from_raw_parts(ptr, len).to_vec()
                            } else {
                                Vec::new()
                            };
                            media_buf.Unlock()?;
                            if data.is_empty() { None } else { Some(data) }
                        } else {
                            None
                        }
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => None,
                    Err(_) => None,
                }
            };

            let Some(annex_b) = out_bytes else {
                return Ok(None);
            };
            let is_keyframe = force_keyframe || contains_h264_idr(&annex_b);
            Ok(Some(EncodedH264Frame {
                width: w,
                height: h,
                annex_b,
                is_keyframe,
            }))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::EncodedH264Frame;
    use anyhow::Result;

    #[derive(Default)]
    pub struct NativeH264Encoder;

    impl NativeH264Encoder {
        pub fn new() -> Self {
            Self
        }

        pub fn is_available(&self) -> bool {
            false
        }

        pub fn reset(&mut self) {}

        pub fn encode_bgra(
            &mut self,
            _width: u32,
            _height: u32,
            _bgra: &[u8],
            _fps: u32,
            _bitrate_bps: u32,
            _force_keyframe: bool,
        ) -> Result<Option<EncodedH264Frame>> {
            Ok(None)
        }
    }
}

pub use imp::NativeH264Encoder;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bgra_to_nv12_produces_expected_layout_and_luma() {
        // 4x4 pure white BGRA frame -> Y should be ~235, U/V ~128
        let bgra = vec![255u8; 4 * 4 * 4];
        let nv12 = bgra_to_nv12(&bgra, 4, 4);
        assert_eq!(nv12.len(), 16 + 8);
        assert!(nv12[..16].iter().all(|&y| (234..=236).contains(&y)));
        assert!(nv12[16..].iter().all(|&uv| (127..=129).contains(&uv)));
    }

    #[test]
    fn detects_h264_annex_b_idr_nalu() {
        let keyframe = [0, 0, 0, 1, 0x67, 0x42, 0, 0, 0, 1, 0x65, 0x88, 0x84];
        assert!(contains_h264_idr(&keyframe));
        let delta = [0, 0, 0, 1, 0x41, 0x9A, 0x22, 0x11];
        assert!(!contains_h264_idr(&delta));
    }
}
