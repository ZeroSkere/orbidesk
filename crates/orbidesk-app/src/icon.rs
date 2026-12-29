//! Anti-aliased procedural Orbidesk emblem renderer for native OS window & taskbar icons.
//! 100% pure safe Rust (`#![forbid(unsafe_code)]`) — zero external image/CMake dependencies.

use tao::window::Icon;

/// Render the Orbidesk orbital emblem as tightly-packed RGBA8 pixels (`size x size`).
pub fn render_orbidesk_rgba(size: u32) -> Vec<u8> {
    let mut pixels = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    let cx = (s - 1.0) * 0.5;
    let cy = (s - 1.0) * 0.5;
    let half = s * 0.46;
    let corner = s * 0.22;

    // Satellite dot positioned at -40 deg on the orbital ring
    let ring_r = s * 0.285;
    let ring_half_w = s * 0.048;
    let sat_angle = -0.72_f32;
    let sat_x = cx + ring_r * sat_angle.cos();
    let sat_y = cy + ring_r * sat_angle.sin();
    let sat_r = s * 0.072;
    let core_r = s * 0.11;

    for y in 0..size {
        for x in 0..size {
            let fx = x as f32;
            let fy = y as f32;
            let dx = fx - cx;
            let dy = fy - cy;

            // Signed distance to rounded squircle tile
            let qx = dx.abs() - (half - corner);
            let qy = dy.abs() - (half - corner);
            let sd_box = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner;

            // Smooth 1px anti-aliasing
            let tile_alpha = (0.5 - sd_box).clamp(0.0, 1.0);
            if tile_alpha <= 0.0 {
                continue;
            }

            // Base obsidian surface (#12151A) + crisp 1.5px border (#292F38)
            let border_t = ((sd_box + 1.8) / 1.2).clamp(0.0, 1.0);
            let mut r = 0x12 as f32 * (1.0 - border_t) + 0x29 as f32 * border_t;
            let mut g = 0x15 as f32 * (1.0 - border_t) + 0x2F as f32 * border_t;
            let mut b = 0x1A as f32 * (1.0 - border_t) + 0x38 as f32 * border_t;

            let dist = dx.hypot(dy);

            // Subtle cobalt inner glow around the ring
            let ring_dist = (dist - ring_r).abs();
            let halo = (1.0 - (ring_dist / (s * 0.12)).clamp(0.0, 1.0)).powi(2) * 0.22;
            r = r * (1.0 - halo) + 0x64 as f32 * halo;
            g = g * (1.0 - halo) + 0x89 as f32 * halo;
            b = b * (1.0 - halo) + 0xF5 as f32 * halo;

            // Cobalt orbital ring (#6489F5)
            let ring_cov = (ring_half_w + 0.6 - ring_dist).clamp(0.0, 1.0);
            if ring_cov > 0.0 {
                r = r * (1.0 - ring_cov) + 0x64 as f32 * ring_cov;
                g = g * (1.0 - ring_cov) + 0x89 as f32 * ring_cov;
                b = b * (1.0 - ring_cov) + 0xF5 as f32 * ring_cov;
            }

            // Center precision node (#E8ECF2)
            let core_cov = (core_r + 0.6 - dist).clamp(0.0, 1.0);
            if core_cov > 0.0 {
                r = r * (1.0 - core_cov) + 0xE8 as f32 * core_cov;
                g = g * (1.0 - core_cov) + 0xEC as f32 * core_cov;
                b = b * (1.0 - core_cov) + 0xF2 as f32 * core_cov;
            }

            // Orbiting satellite node (#7A9BF7 with #E8ECF2 highlight)
            let sat_dist = (fx - sat_x).hypot(fy - sat_y);
            let sat_cov = (sat_r + 0.6 - sat_dist).clamp(0.0, 1.0);
            if sat_cov > 0.0 {
                r = r * (1.0 - sat_cov) + 0xE8 as f32 * sat_cov;
                g = g * (1.0 - sat_cov) + 0xEC as f32 * sat_cov;
                b = b * (1.0 - sat_cov) + 0xF2 as f32 * sat_cov;
            }

            let idx = ((y * size + x) * 4) as usize;
            pixels[idx] = r.round().clamp(0.0, 255.0) as u8;
            pixels[idx + 1] = g.round().clamp(0.0, 255.0) as u8;
            pixels[idx + 2] = b.round().clamp(0.0, 255.0) as u8;
            pixels[idx + 3] = (tile_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }

    pixels
}

/// Build a 64x64 `tao::window::Icon` for the OS taskbar, Alt+Tab switcher, and titlebar.
pub fn orbidesk_window_icon() -> Option<Icon> {
    const SIZE: u32 = 64;
    let rgba = render_orbidesk_rgba(SIZE);
    Icon::from_rgba(rgba, SIZE, SIZE).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_valid_64x64_icon_rgba() {
        let rgba = render_orbidesk_rgba(64);
        assert_eq!(rgba.len(), 64 * 64 * 4);
        // Center pixel must be opaque bright core (#E8ECF2)
        let center_idx = ((32 * 64 + 32) * 4) as usize;
        assert_eq!(rgba[center_idx + 3], 255);
        assert!(rgba[center_idx] > 200);
        // Corner pixel outside rounded squircle must be transparent
        assert_eq!(rgba[3], 0);
        assert!(orbidesk_window_icon().is_some());
    }
}
