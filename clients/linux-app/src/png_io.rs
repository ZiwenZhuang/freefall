//! Minimal zero-dependency RGBA PNG encoder and Freefall app icon renderer
//! (`--write-icon PATH.png [--size 256]`, matching `app/scripts/make_icon.swift`).

use std::path::Path;

/// Write an RGBA8 image (`width * height * 4` bytes) as a valid PNG file.
pub fn write_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> std::io::Result<()> {
    assert_eq!(rgba.len(), (width as usize) * (height as usize) * 4);
    let bytes = encode_rgba_png(width, height, rgba);
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, bytes)
}

/// Encode RGBA8 pixels into PNG bytes using uncompressed (stored) zlib blocks.
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    // PNG signature.
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    // IHDR: width, height, bit_depth=8, color_type=6 (RGBA), compression=0, filter=0, interlace=0.
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    push_chunk(&mut out, b"IHDR", &ihdr);

    // Build raw scanlines (filter byte 0 + RGBA row).
    let row_bytes = (width as usize) * 4;
    let mut raw = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..height as usize {
        raw.push(0); // filter: None
        let start = y * row_bytes;
        raw.extend_from_slice(&rgba[start..start + row_bytes]);
    }

    // Wrap raw scanlines in a valid zlib stream using stored deflate blocks (max 65535 bytes each).
    let mut zlib = Vec::with_capacity(raw.len() + raw.len() / 65535 * 5 + 16);
    zlib.push(0x78); // CMF: deflate, 32K window
    zlib.push(0x01); // FLG: no dict, check bits (0x7801 % 31 == 0)
    let mut pos = 0;
    while pos < raw.len() {
        let end = (pos + 65535).min(raw.len());
        let is_final = end == raw.len();
        let len = (end - pos) as u16;
        zlib.push(if is_final { 0x01 } else { 0x00 });
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(&raw[pos..end]);
        pos = end;
    }
    if raw.is_empty() {
        zlib.extend_from_slice(&[0x01, 0x00, 0x00, 0xFF, 0xFF]);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    push_chunk(&mut out, b"IDAT", &zlib);

    // IEND
    push_chunk(&mut out, b"IEND", &[]);
    out
}

fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(kind, data);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32(kind: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in kind.iter().chain(data.iter()) {
        crc ^= b as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut s1: u32 = 1;
    let mut s2: u32 = 0;
    for &b in data {
        s1 = (s1 + b as u32) % MOD;
        s2 = (s2 + s1) % MOD;
    }
    (s2 << 16) | s1
}

/// Rasterize the Freefall desktop icon (Drop mark on Stratos midnight squircle
/// with canopy ambient glow, matching `app/scripts/make_icon.swift`).
pub fn render_app_icon(size: u32) -> Vec<u8> {
    let size = size.clamp(16, 1024);
    let s = size as f32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];

    let inset = s * (100.0 / 1024.0);
    let box_w = s - 2.0 * inset;
    let box_min = inset;
    let box_max = s - inset;
    let box_mid = s * 0.5;
    let radius = box_w * 0.225;

    let drop_box_size = box_w * 0.72;
    let drop_x0 = box_mid - drop_box_size * 0.5;
    let drop_y0 = box_mid - drop_box_size * 0.5;
    let k = drop_box_size / 28.0;

    // 2x2 supersampling for crisp anti-aliased edges.
    let sub = [0.25f32, 0.75f32];
    for py in 0..size {
        for px in 0..size {
            let mut acc = [0.0f32; 4];
            for &sy in &sub {
                for &sx in &sub {
                    let x = px as f32 + sx;
                    let y = py as f32 + sy;
                    let sample = sample_icon_pixel(
                        x, y, box_min, box_max, box_w, box_mid, radius, drop_x0, drop_y0, k,
                    );
                    for i in 0..4 {
                        acc[i] += sample[i] * 0.25;
                    }
                }
            }
            let idx = ((py * size + px) * 4) as usize;
            let a = acc[3].clamp(0.0, 1.0);
            if a > 1e-4 {
                rgba[idx] = ((acc[0] / a).clamp(0.0, 1.0) * 255.0).round() as u8;
                rgba[idx + 1] = ((acc[1] / a).clamp(0.0, 1.0) * 255.0).round() as u8;
                rgba[idx + 2] = ((acc[2] / a).clamp(0.0, 1.0) * 255.0).round() as u8;
                rgba[idx + 3] = (a * 255.0).round() as u8;
            }
        }
    }
    rgba
}

#[allow(clippy::too_many_arguments)]
fn sample_icon_pixel(
    x: f32,
    y: f32,
    box_min: f32,
    _box_max: f32,
    box_w: f32,
    box_mid: f32,
    radius: f32,
    drop_x0: f32,
    drop_y0: f32,
    k: f32,
) -> [f32; 4] {
    let sd_box = sdf_rounded_box(x - box_mid, y - box_mid, box_w * 0.5, box_w * 0.5, radius);
    if sd_box > 1.0 {
        return [0.0; 4];
    }
    let box_alpha = (0.5 - sd_box).clamp(0.0, 1.0);

    // Stratos midnight linear gradient (top-left -> bottom-right).
    let t_bg = (((x - box_min) + (y - box_min)) / (2.0 * box_w)).clamp(0.0, 1.0);
    let mut rgb = lerp3([0x1C, 0x23, 0x3B], [0x12, 0x17, 0x2A], [0x0B, 0x0E, 0x1A], t_bg);

    // Warm canopy ambient glow behind the Drop.
    let gx = box_mid + box_w * 0.04;
    let gy = box_mid + box_w * 0.06;
    let gd = ((x - gx).hypot(y - gy) / (box_w * 0.58)).clamp(0.0, 1.0);
    let glow_a = if gd < 0.45 {
        0.34 + (0.10 - 0.34) * (gd / 0.45)
    } else {
        0.10 * (1.0 - (gd - 0.45) / 0.55)
    };
    rgb = blend_rgb(rgb, [1.0, 0x62 as f32 / 255.0, 0x33 as f32 / 255.0], glow_a);

    // Inner glass rim.
    if sd_box.abs() < (box_w * 0.008).max(1.0) {
        rgb = blend_rgb(rgb, [1.0, 1.0, 1.0], 0.14);
    }

    // DropShape in 28x28 unit space.
    let ux = (x - drop_x0) / k;
    let uy = (y - drop_y0) / k;
    let inside_drop = point_in_drop(ux, uy);
    if inside_drop {
        // Canopy gradient from (3,3) to (23,24).
        let t_d = (((ux - 3.0) * 20.0 + (uy - 3.0) * 21.0) / (20.0 * 20.0 + 21.0 * 21.0))
            .clamp(0.0, 1.0);
        let mut drgb = lerp3([0xFF, 0x96, 0x66], [0xFF, 0x62, 0x33], [0xDF, 0x42, 0x16], t_d);
        // Specular highlight ellipse at (13.6, 13.8), rotated -45 deg, radii (4.2, 2.4).
        let dx = ux - 13.6;
        let dy = uy - 13.8;
        let inv_s2 = std::f32::consts::FRAC_1_SQRT_2;
        let rx = (dx - dy) * inv_s2;
        let ry = (dx + dy) * inv_s2;
        if (rx / 4.2).powi(2) + (ry / 2.4).powi(2) <= 1.0 {
            drgb = blend_rgb(drgb, [1.0, 1.0, 1.0], 0.34);
        }
        rgb = drgb;
    }

    [rgb[0] * box_alpha, rgb[1] * box_alpha, rgb[2] * box_alpha, box_alpha]
}

/// Exact inside test for the 28x28 DropShape: union of circle (16,16) r=9
/// and the triangle (3,3)-(18.43,7.34)-(7.34,18.43).
pub fn point_in_drop(x: f32, y: f32) -> bool {
    let dx = x - 16.0;
    let dy = y - 16.0;
    if dx * dx + dy * dy <= 81.0 {
        return true;
    }
    point_in_triangle((x, y), (3.0, 3.0), (18.43, 7.34), (7.34, 18.43))
}

fn point_in_triangle(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let sign = |p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)| {
        (p1.0 - p3.0) * (p2.1 - p3.1) - (p2.0 - p3.0) * (p1.1 - p3.1)
    };
    let d1 = sign(p, a, b);
    let d2 = sign(p, b, c);
    let d3 = sign(p, c, a);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

fn sdf_rounded_box(px: f32, py: f32, bx: f32, by: f32, r: f32) -> f32 {
    let qx = px.abs() - bx + r;
    let qy = py.abs() - by + r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn lerp3(a: [u8; 3], b: [u8; 3], c: [u8; 3], t: f32) -> [f32; 3] {
    let (c0, c1, f) = if t < 0.55 {
        (a, b, t / 0.55)
    } else {
        (b, c, (t - 0.55) / 0.45)
    };
    let f = f.clamp(0.0, 1.0);
    [
        (c0[0] as f32 + (c1[0] as f32 - c0[0] as f32) * f) / 255.0,
        (c0[1] as f32 + (c1[1] as f32 - c0[1] as f32) * f) / 255.0,
        (c0[2] as f32 + (c1[2] as f32 - c0[2] as f32) * f) / 255.0,
    ]
}

fn blend_rgb(dst: [f32; 3], src: [f32; 3], a: f32) -> [f32; 3] {
    let a = a.clamp(0.0, 1.0);
    [
        dst[0] * (1.0 - a) + src[0] * a,
        dst[1] * (1.0 - a) + src[1] * a,
        dst[2] * (1.0 - a) + src[2] * a,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_png_header_and_iend() {
        let rgba = render_app_icon(32);
        assert_eq!(rgba.len(), 32 * 32 * 4);
        // Center pixel should be opaque orange-ish (the Drop).
        let c = ((16 * 32 + 16) * 4) as usize;
        assert!(rgba[c + 3] > 200);
        assert!(rgba[c] > rgba[c + 2]);
        let png = encode_rgba_png(32, 32, &rgba);
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    }
}
