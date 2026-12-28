#![forbid(unsafe_code)]

use anyhow::{anyhow, Result};
use fast_image_resize::{images::Image, PixelType, ResizeAlg, ResizeOptions, Resizer};
use jpeg_encoder::{ColorType, Encoder};
use orbidesk_proto::{CodecMode, DirtyTile, FrameCodec, VideoFramePacket};

pub const DEFAULT_TILE_SIZE: u32 = 128;

#[derive(Debug, Clone)]
pub struct EncoderConfig {
    pub mode: CodecMode,
    pub max_width: u32,
    pub jpeg_quality: u8,
    pub tile_size: u32,
}

impl Default for EncoderConfig {
    fn default() -> Self {
        Self {
            mode: CodecMode::Balanced,
            max_width: 1920,
            jpeg_quality: 75,
            tile_size: DEFAULT_TILE_SIZE,
        }
    }
}

/// Hybrid encoder that tracks per-tile FNV-1a hashes to send only changed regions.
pub struct FrameEncoder {
    config: EncoderConfig,
    prev_hashes: Vec<u64>,
    prev_dims: (u32, u32),
    frame_seq: u64,
    resizer: Resizer,
}

impl FrameEncoder {
    pub fn new(config: EncoderConfig) -> Self {
        Self {
            config,
            prev_hashes: Vec::new(),
            prev_dims: (0, 0),
            frame_seq: 0,
            resizer: Resizer::new(),
        }
    }

    pub fn set_config(&mut self, config: EncoderConfig) {
        self.config = config;
        self.prev_hashes.clear();
    }

    pub fn config(&self) -> &EncoderConfig {
        &self.config
    }

    /// Encode a BGRA32 frame into a `VideoFramePacket`.
    /// Returns `Ok(None)` when the frame is visually identical to the previous one.
    pub fn encode_bgra(
        &mut self,
        monitor_index: u32,
        width: u32,
        height: u32,
        bgra: &[u8],
        captured_ms: u64,
        force_keyframe: bool,
    ) -> Result<Option<VideoFramePacket>> {
        if bgra.len() < (width as usize) * (height as usize) * 4 {
            return Err(anyhow!("BGRA buffer too small for {width}x{height}"));
        }

        let (scaled_w, scaled_h, owned_scaled);
        let src_bgra: &[u8] = if self.config.max_width > 0 && width > self.config.max_width {
            let ratio = self.config.max_width as f64 / width as f64;
            scaled_w = self.config.max_width;
            scaled_h = ((height as f64 * ratio).round() as u32).max(1);
            let mut src_buf = bgra[..(width as usize * height as usize * 4)].to_vec();
            let src = Image::from_slice_u8(width, height, &mut src_buf, PixelType::U8x4)?;
            let mut dst = Image::new(scaled_w, scaled_h, PixelType::U8x4);
            let opts = ResizeOptions::new()
                .resize_alg(ResizeAlg::Convolution(fast_image_resize::FilterType::Bilinear));
            self.resizer.resize(&src, &mut dst, &opts)?;
            owned_scaled = dst.into_vec();
            &owned_scaled
        } else {
            scaled_w = width;
            scaled_h = height;
            owned_scaled = Vec::new();
            let _ = &owned_scaled;
            bgra
        };

        self.frame_seq = self.frame_seq.wrapping_add(1);

        if self.config.mode == CodecMode::Fast {
            let rgb = bgra_to_rgb(src_bgra, scaled_w, scaled_h);
            let jpeg = encode_jpeg_rgb(&rgb, scaled_w, scaled_h, self.config.jpeg_quality)?;
            return Ok(Some(VideoFramePacket {
                frame_id: self.frame_seq,
                monitor_index,
                width: scaled_w,
                height: scaled_h,
                codec: FrameCodec::JpegFull,
                tiles: vec![DirtyTile {
                    x: 0,
                    y: 0,
                    width: scaled_w,
                    height: scaled_h,
                    data: jpeg,
                }],
                is_keyframe: true,
                captured_ms,
            }));
        }

        let tile_sz = self.config.tile_size.max(32);
        let cols = scaled_w.div_ceil(tile_sz);
        let rows = scaled_h.div_ceil(tile_sz);
        let total_tiles = (cols * rows) as usize;
        let is_keyframe =
            force_keyframe || self.prev_dims != (scaled_w, scaled_h) || self.prev_hashes.len() != total_tiles;

        if is_keyframe {
            self.prev_hashes = vec![0u64; total_tiles];
            self.prev_dims = (scaled_w, scaled_h);
        }

        let mut dirty_tiles = Vec::new();
        let stride = (scaled_w as usize) * 4;

        for row in 0..rows {
            for col in 0..cols {
                let idx = (row * cols + col) as usize;
                let tx = col * tile_sz;
                let ty = row * tile_sz;
                let tw = (scaled_w - tx).min(tile_sz);
                let th = (scaled_h - ty).min(tile_sz);
                let tile_bgra = extract_tile_bgra(src_bgra, stride, tx, ty, tw, th);
                let hash = hash_bytes(&tile_bgra);

                if !is_keyframe && self.prev_hashes[idx] == hash {
                    continue;
                }
                self.prev_hashes[idx] = hash;

                let data = match self.config.mode {
                    CodecMode::CrispText => lz4_flex::compress_prepend_size(&tile_bgra),
                    CodecMode::Hd60 | CodecMode::Balanced | CodecMode::Fast => {
                        let rgb = bgra_to_rgb(&tile_bgra, tw, th);
                        encode_jpeg_rgb(&rgb, tw, th, self.config.jpeg_quality)?
                    }
                };
                dirty_tiles.push(DirtyTile {
                    x: tx,
                    y: ty,
                    width: tw,
                    height: th,
                    data,
                });
            }
        }

        if dirty_tiles.is_empty() {
            return Ok(None);
        }

        let codec = match self.config.mode {
            CodecMode::CrispText => FrameCodec::Lz4BgraTiles,
            CodecMode::Hd60 | CodecMode::Balanced | CodecMode::Fast => FrameCodec::JpegTiles,
        };

        Ok(Some(VideoFramePacket {
            frame_id: self.frame_seq,
            monitor_index,
            width: scaled_w,
            height: scaled_h,
            codec,
            tiles: dirty_tiles,
            is_keyframe,
            captured_ms,
        }))
    }
}

/// Decode a `VideoFramePacket` into a full BGRA32 framebuffer (used by MCP `orbidesk_observe` and tests).
pub struct FrameDecoder {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl Default for FrameDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self {
            width: 0,
            height: 0,
            bgra: Vec::new(),
        }
    }

    pub fn apply_lz4_packet(&mut self, packet: &VideoFramePacket) -> Result<()> {
        if packet.codec != FrameCodec::Lz4BgraTiles {
            return Err(anyhow!("expected Lz4BgraTiles packet"));
        }
        if self.width != packet.width || self.height != packet.height {
            self.width = packet.width;
            self.height = packet.height;
            self.bgra = vec![0u8; (packet.width as usize) * (packet.height as usize) * 4];
        }
        let dst_stride = (self.width as usize) * 4;
        for tile in &packet.tiles {
            let raw = lz4_flex::decompress_size_prepended(&tile.data)
                .map_err(|e| anyhow!("lz4 decompress failed: {e}"))?;
            let row_bytes = (tile.width as usize) * 4;
            if raw.len() != row_bytes * (tile.height as usize) {
                return Err(anyhow!("tile dimensions mismatch"));
            }
            for y in 0..tile.height as usize {
                let dst_off = (tile.y as usize + y) * dst_stride + (tile.x as usize) * 4;
                let src_off = y * row_bytes;
                self.bgra[dst_off..dst_off + row_bytes]
                    .copy_from_slice(&raw[src_off..src_off + row_bytes]);
            }
        }
        Ok(())
    }

    /// Snapshot current BGRA framebuffer as a JPEG for MCP/preview output.
    pub fn to_jpeg(&self, quality: u8) -> Result<Vec<u8>> {
        if self.width == 0 || self.height == 0 {
            return Err(anyhow!("no frame decoded yet"));
        }
        let rgb = bgra_to_rgb(&self.bgra, self.width, self.height);
        encode_jpeg_rgb(&rgb, self.width, self.height, quality)
    }
}

/// Adaptive FPS / JPEG quality controller driven by live RTT and encode duration.
#[derive(Debug, Clone)]
pub struct AdaptiveController {
    pub target_fps: u8,
    pub max_fps: u8,
    pub jpeg_quality: u8,
}

impl Default for AdaptiveController {
    fn default() -> Self {
        Self {
            target_fps: 30,
            max_fps: 60,
            jpeg_quality: 78,
        }
    }
}

impl AdaptiveController {
    pub fn set_limits(&mut self, max_fps: u8, base_quality: u8) {
        self.max_fps = max_fps.clamp(10, 60);
        self.target_fps = self.target_fps.min(self.max_fps).max(10);
        self.jpeg_quality = base_quality.clamp(35, 95);
    }

    pub fn update(&mut self, rtt_ms: f64, encode_ms: f64) {
        if rtt_ms > 180.0 || encode_ms > 45.0 {
            self.target_fps = (self.target_fps.saturating_sub(5)).max(10);
            self.jpeg_quality = (self.jpeg_quality.saturating_sub(8)).max(45);
        } else if rtt_ms < 45.0 && encode_ms < 16.0 {
            self.target_fps = (self.target_fps.saturating_add(5)).min(self.max_fps);
            self.jpeg_quality = (self.jpeg_quality.saturating_add(3)).min(90);
        }
    }
}

/// Decompress an LZ4-compressed BGRA tile into tightly-packed RGBA bytes for browser Canvas `ImageData`.
pub fn decompress_lz4_bgra_to_rgba(lz4_data: &[u8]) -> Result<Vec<u8>> {
    let mut buf = lz4_flex::decompress_size_prepended(lz4_data)
        .map_err(|e| anyhow!("lz4 tile decompress failed: {e}"))?;
    for px in buf.as_chunks_mut::<4>().0 {
        px.swap(0, 2); // BGRA -> RGBA
        px[3] = 255;
    }
    Ok(buf)
}

pub fn bgra_to_rgb(bgra: &[u8], width: u32, height: u32) -> Vec<u8> {
    let pixels = (width as usize) * (height as usize);
    let mut rgb = Vec::with_capacity(pixels * 3);
    for px in bgra.as_chunks::<4>().0.iter().take(pixels) {
        rgb.push(px[2]);
        rgb.push(px[1]);
        rgb.push(px[0]);
    }
    rgb
}

pub fn encode_jpeg_rgb(rgb: &[u8], width: u32, height: u32, quality: u8) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity((width as usize * height as usize) / 8 + 1024);
    let encoder = Encoder::new(&mut out, quality.clamp(30, 95));
    encoder.encode(rgb, width as u16, height as u16, ColorType::Rgb)?;
    Ok(out)
}

fn extract_tile_bgra(src: &[u8], stride: usize, tx: u32, ty: u32, tw: u32, th: u32) -> Vec<u8> {
    let row_bytes = (tw as usize) * 4;
    let mut out = Vec::with_capacity(row_bytes * (th as usize));
    for y in 0..th as usize {
        let off = (ty as usize + y) * stride + (tx as usize) * 4;
        out.extend_from_slice(&src[off..off + row_bytes]);
    }
    out
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for chunk in bytes.chunks(8) {
        let mut word = 0u64;
        for (i, &b) in chunk.iter().enumerate() {
            word |= (b as u64) << (i * 8);
        }
        h ^= word;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_tile_diff_and_lz4_lossless_roundtrip() {
        let w = 256u32;
        let h = 256u32;
        let mut frame = vec![0x20u8; (w * h * 4) as usize];

        let mut enc = FrameEncoder::new(EncoderConfig {
            mode: CodecMode::CrispText,
            max_width: 1920,
            jpeg_quality: 80,
            tile_size: 128,
        });
        let mut dec = FrameDecoder::new();

        // Keyframe sends all 4 tiles
        let p1 = enc.encode_bgra(0, w, h, &frame, 1, false).unwrap().unwrap();
        assert!(p1.is_keyframe);
        assert_eq!(p1.tiles.len(), 4);
        dec.apply_lz4_packet(&p1).unwrap();
        assert_eq!(dec.bgra, frame);

        // Identical frame sends nothing
        assert!(enc.encode_bgra(0, w, h, &frame, 2, false).unwrap().is_none());

        // Modify only top-left corner -> sends 1 dirty tile
        frame[0] = 0xFF;
        frame[1] = 0x80;
        let p2 = enc.encode_bgra(0, w, h, &frame, 3, false).unwrap().unwrap();
        assert!(!p2.is_keyframe);
        assert_eq!(p2.tiles.len(), 1);
        dec.apply_lz4_packet(&p2).unwrap();
        assert_eq!(dec.bgra, frame);
    }

    #[test]
    fn balanced_jpeg_tile_and_adaptive_controller() {
        let w = 256u32;
        let h = 128u32;
        let frame = vec![0x64u8; (w * h * 4) as usize];
        let mut enc = FrameEncoder::new(EncoderConfig::default());
        let pkt = enc.encode_bgra(0, w, h, &frame, 1, false).unwrap().unwrap();
        assert_eq!(pkt.codec, FrameCodec::JpegTiles);
        assert!(!pkt.tiles.is_empty());

        let mut ctrl = AdaptiveController::default();
        ctrl.update(250.0, 50.0);
        assert!(ctrl.target_fps < 30);
        assert!(ctrl.jpeg_quality < 75);
    }
}
