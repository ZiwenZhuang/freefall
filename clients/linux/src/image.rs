//! Pixels from the X server to a wire JPEG. Pure, so it is tested on any OS:
//! pixel formats, the Private-mode mask, the downscale and the frame size.
//!
//! Sizing mirrors the macOS client (`Mapping.frameSize`, `CaptureOptions`):
//! the long edge is capped at 1280 pixels, never upscaled, JPEG quality 0.7.

/// Long-edge cap of a frame in pixels (macOS `CaptureOptions.maxEdge`).
pub const MAX_EDGE: u32 = 1280;
/// JPEG quality 0..100 (macOS `CaptureOptions.jpegQuality` 0.7).
pub const JPEG_QUALITY: u8 = 70;

/// Size of a frame showing `w_pt` x `h_pt` points at `scale` pixels per
/// point, long edge capped at `max_edge` (macOS `Mapping.frameSize`).
pub fn frame_size(w_pt: f64, h_pt: f64, scale: f64, max_edge: u32) -> (u32, u32) {
    let (pw, ph) = (w_pt * scale, h_pt * scale);
    let long = pw.max(ph);
    let k = if long > max_edge as f64 { max_edge as f64 / long } else { 1.0 };
    (((pw * k).round() as u32).max(1), ((ph * k).round() as u32).max(1))
}

/// How one pixel of a Z_PIXMAP image is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelFormat {
    /// 3 or 4.
    pub bytes_per_pixel: usize,
    pub red_shift: u8,
    pub green_shift: u8,
    pub blue_shift: u8,
    /// Server image byte order is MSBFirst.
    pub msb_first: bool,
}

impl PixelFormat {
    /// The usual TrueColor layout of depth 24 and 32 visuals on little-endian
    /// servers: bytes B, G, R, X.
    pub const BGRX: PixelFormat =
        PixelFormat { bytes_per_pixel: 4, red_shift: 16, green_shift: 8, blue_shift: 0, msb_first: false };

    /// From the visual's channel masks and the pixmap format's bits per
    /// pixel. Only 8-bit channels (depth 24 and 32 TrueColor) are supported.
    pub fn from_masks(bits_per_pixel: u8, red: u32, green: u32, blue: u32, msb_first: bool) -> Result<Self, String> {
        let shift = |m: u32| -> Result<u8, String> {
            if m == 0 || m >> m.trailing_zeros() != 0xff {
                return Err(format!("unsupported visual channel mask {m:#x} (8-bit TrueColor needed)"));
            }
            Ok(m.trailing_zeros() as u8)
        };
        let bytes_per_pixel = match bits_per_pixel {
            24 => 3,
            32 => 4,
            b => return Err(format!("unsupported {b} bits per pixel (24 or 32 needed)")),
        };
        Ok(PixelFormat { bytes_per_pixel, red_shift: shift(red)?, green_shift: shift(green)?, blue_shift: shift(blue)?, msb_first })
    }

    fn is_bgrx(&self) -> bool {
        *self == Self::BGRX || (self.bytes_per_pixel == 4 && !self.msb_first && (self.red_shift, self.green_shift, self.blue_shift) == (16, 8, 0))
    }

    #[inline(always)]
    fn rgb(&self, row: &[u8], x: usize) -> [u8; 3] {
        let o = x * self.bytes_per_pixel;
        let v = match (self.bytes_per_pixel, self.msb_first) {
            (4, false) => u32::from_le_bytes([row[o], row[o + 1], row[o + 2], row[o + 3]]),
            (4, true) => u32::from_be_bytes([row[o], row[o + 1], row[o + 2], row[o + 3]]),
            (_, false) => u32::from_le_bytes([row[o], row[o + 1], row[o + 2], 0]),
            (_, true) => u32::from_be_bytes([0, row[o], row[o + 1], row[o + 2]]),
        };
        [(v >> self.red_shift) as u8, (v >> self.green_shift) as u8, (v >> self.blue_shift) as u8]
    }
}

/// Bytes per row of a Z_PIXMAP image (rows are padded to `scanline_pad` bits).
pub fn stride(width: usize, bits_per_pixel: u8, scanline_pad: u8) -> usize {
    let bits = width * bits_per_pixel as usize;
    let pad = scanline_pad.max(8) as usize;
    bits.div_ceil(pad) * pad / 8
}

/// A server image: `height` rows of `stride` bytes.
#[derive(Debug, Clone)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    pub format: PixelFormat,
    pub data: Vec<u8>,
}

impl Image {
    /// All black, BGRX.
    pub fn black(width: usize, height: usize) -> Image {
        Image { width, height, stride: width * 4, format: PixelFormat::BGRX, data: vec![0; width * height * 4] }
    }

    pub fn new(width: usize, height: usize, stride: usize, format: PixelFormat, data: Vec<u8>) -> Result<Image, String> {
        let need = if height == 0 { 0 } else { stride * (height - 1) + width * format.bytes_per_pixel };
        if data.len() < need || stride < width * format.bytes_per_pixel {
            return Err(format!("image data too short: {} bytes for {width}x{height}", data.len()));
        }
        Ok(Image { width, height, stride, format, data })
    }

    fn row(&self, y: usize) -> &[u8] {
        &self.data[y * self.stride..y * self.stride + self.width * self.format.bytes_per_pixel]
    }

    /// Copy `src` into this BGRX image with its top-left at `(dx, dy)`,
    /// clipped to `clip` (`[x, y, w, h]` in this image's pixels).
    pub fn blit(&mut self, src: &Image, dx: i64, dy: i64, clip: [i64; 4]) {
        debug_assert!(self.format.is_bgrx());
        let x0 = dx.max(clip[0]).max(0);
        let y0 = dy.max(clip[1]).max(0);
        let x1 = (dx + src.width as i64).min(clip[0] + clip[2]).min(self.width as i64);
        let y1 = (dy + src.height as i64).min(clip[1] + clip[3]).min(self.height as i64);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let fast = src.format.is_bgrx();
        for y in y0..y1 {
            let srow = src.row((y - dy) as usize);
            let d = y as usize * self.stride;
            let drow = &mut self.data[d..d + self.width * 4];
            if fast {
                let s = (x0 - dx) as usize * 4;
                drow[x0 as usize * 4..x1 as usize * 4].copy_from_slice(&srow[s..s + (x1 - x0) as usize * 4]);
            } else {
                for x in x0..x1 {
                    let [r, g, b] = src.format.rgb(srow, (x - dx) as usize);
                    let o = x as usize * 4;
                    drow[o..o + 4].copy_from_slice(&[b, g, r, 0]);
                }
            }
        }
    }

    /// Black out every pixel outside `keep` (`[x, y, w, h]` in this image's
    /// pixels). Rows are cleared span by span, never pixel by pixel.
    pub fn mask_outside(&mut self, keep: &[[i64; 4]]) {
        let (w, bpp) = (self.width as i64, self.format.bytes_per_pixel);
        let mut spans: Vec<(i64, i64)> = Vec::with_capacity(keep.len());
        for y in 0..self.height {
            let yi = y as i64;
            spans.clear();
            spans.extend(
                keep.iter()
                    .filter(|r| yi >= r[1] && yi < r[1] + r[3])
                    .map(|r| (r[0].clamp(0, w), (r[0] + r[2]).clamp(0, w)))
                    .filter(|(a, b)| b > a),
            );
            spans.sort_unstable();
            let row = &mut self.data[y * self.stride..y * self.stride + self.width * bpp];
            let mut x = 0i64;
            for &(a, b) in &spans {
                if a > x {
                    row[x as usize * bpp..a as usize * bpp].fill(0);
                }
                x = x.max(b);
            }
            if x < w {
                row[x as usize * bpp..].fill(0);
            }
        }
    }

    /// Black out every pixel inside `rects` (Freefall's own windows).
    pub fn clear_rects(&mut self, rects: &[[i64; 4]]) {
        let (w, h, bpp) = (self.width as i64, self.height as i64, self.format.bytes_per_pixel);
        for r in rects {
            let (x0, x1) = (r[0].clamp(0, w) as usize, (r[0] + r[2]).clamp(0, w) as usize);
            let (y0, y1) = (r[1].clamp(0, h) as usize, (r[1] + r[3]).clamp(0, h) as usize);
            if x1 <= x0 {
                continue;
            }
            for y in y0..y1 {
                self.data[y * self.stride + x0 * bpp..y * self.stride + x1 * bpp].fill(0);
            }
        }
    }

    /// Black out every pixel whose `mask` byte (row-major, `width` per row) is 0.
    pub fn apply_mask(&mut self, mask: &[u8]) {
        let bpp = self.format.bytes_per_pixel;
        for y in 0..self.height {
            let m = &mask[y * self.width..(y + 1) * self.width];
            let row = &mut self.data[y * self.stride..y * self.stride + self.width * bpp];
            let mut x = 0;
            while x < self.width {
                if m[x] != 0 {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < self.width && m[x] == 0 {
                    x += 1;
                }
                row[start * bpp..x * bpp].fill(0);
            }
        }
    }

    /// Box-filter downscale to `out_w` x `out_h`, written as packed RGB into
    /// `out` (resized, reused across frames). Never upscales: a larger target
    /// is clamped to the image size.
    pub fn to_rgb(&self, out_w: usize, out_h: usize, out: &mut Vec<u8>) -> (usize, usize) {
        let (ow, oh) = (out_w.clamp(1, self.width.max(1)), out_h.clamp(1, self.height.max(1)));
        out.clear();
        out.resize(ow * oh * 3, 0);
        if self.width == 0 || self.height == 0 {
            return (ow, oh);
        }
        if self.format.is_bgrx() {
            downscale(self, ow, oh, out, |row, x| {
                let o = x * 4;
                [row[o + 2], row[o + 1], row[o]]
            });
        } else {
            let f = self.format;
            downscale(self, ow, oh, out, move |row, x| f.rgb(row, x));
        }
        (ow, oh)
    }
}

fn downscale<F: Fn(&[u8], usize) -> [u8; 3]>(img: &Image, ow: usize, oh: usize, out: &mut [u8], px: F) {
    let (sw, sh) = (img.width, img.height);
    let ranges = |n_out: usize, n_src: usize| -> Vec<(usize, usize)> {
        (0..n_out)
            .map(|i| {
                let a = i * n_src / n_out;
                let b = ((i + 1) * n_src / n_out).max(a + 1).min(n_src);
                (a, b)
            })
            .collect()
    };
    let xs = ranges(ow, sw);
    let ys = ranges(oh, sh);
    if ow == sw && oh == sh {
        for (y, orow) in out.chunks_exact_mut(ow * 3).enumerate() {
            let row = img.row(y);
            for (x, o) in orow.chunks_exact_mut(3).enumerate() {
                o.copy_from_slice(&px(row, x));
            }
        }
        return;
    }
    let mut acc = vec![0u32; ow * 3];
    for (oy, &(y0, y1)) in ys.iter().enumerate() {
        acc.fill(0);
        for y in y0..y1 {
            let row = img.row(y);
            for (ox, &(x0, x1)) in xs.iter().enumerate() {
                let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
                for x in x0..x1 {
                    let [pr, pg, pb] = px(row, x);
                    r += pr as u32;
                    g += pg as u32;
                    b += pb as u32;
                }
                let a = &mut acc[ox * 3..ox * 3 + 3];
                a[0] += r;
                a[1] += g;
                a[2] += b;
            }
        }
        let orow = &mut out[oy * ow * 3..(oy + 1) * ow * 3];
        for (ox, &(x0, x1)) in xs.iter().enumerate() {
            let n = ((x1 - x0) * (y1 - y0)) as u32;
            for c in 0..3 {
                orow[ox * 3 + c] = ((acc[ox * 3 + c] + n / 2) / n) as u8;
            }
        }
    }
}

/// Sample a `COLS x ROWS` (256 x 160) luma grid from packed RGB pixels using
/// the same cell centres and luma weights as `freefall_client_core::frame_gate::FrameGate`.
pub fn luma_grid_rgb(rgb: &[u8], width: usize, height: usize) -> Vec<u8> {
    use freefall_client_core::frame_gate::{COLS, ROWS};
    let mut out = vec![0u8; COLS * ROWS];
    if width == 0 || height == 0 || rgb.len() < width * height * 3 {
        return out;
    }
    let xs: Vec<usize> = (0..COLS).map(|c| (width - 1).min((c * width + width / 2) / COLS) * 3).collect();
    for r in 0..ROWS {
        let row_idx = (height - 1).min((r * height + height / 2) / ROWS);
        let row_start = row_idx * width * 3;
        for (c, &x_off) in xs.iter().enumerate() {
            let o = row_start + x_off;
            let rv = rgb[o] as u32;
            let g = rgb[o + 1] as u32;
            let b = rgb[o + 2] as u32;
            out[r * COLS + c] = ((b * 29 + g * 150 + rv * 77) >> 8) as u8;
        }
    }
    out
}

/// Packed RGB to a baseline JPEG.
pub fn encode_jpeg(rgb: &[u8], width: usize, height: usize, quality: u8) -> Result<Vec<u8>, String> {
    let (w, h) = (u16::try_from(width).map_err(|_| "frame too wide")?, u16::try_from(height).map_err(|_| "frame too tall")?);
    let mut out = Vec::with_capacity(width * height / 4);
    jpeg_encoder::Encoder::new(&mut out, quality)
        .encode(rgb, w, h, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| format!("jpeg: {e}"))?;
    Ok(out)
}

/// `rect` (`[x, y, w, h]` in global points) to integer pixels of an image
/// that shows `region` at `scale` pixels per point. Rounds outward so a kept
/// window never loses its edge pixels to rounding.
pub fn rect_to_pixels(rect: [f64; 4], region: [f64; 4], scale: f64) -> [i64; 4] {
    let x0 = ((rect[0] - region[0]) * scale).floor() as i64;
    let y0 = ((rect[1] - region[1]) * scale).floor() as i64;
    let x1 = ((rect[0] + rect[2] - region[0]) * scale).ceil() as i64;
    let y1 = ((rect[1] + rect[3] - region[1]) * scale).ceil() as i64;
    [x0, y0, x1 - x0, y1 - y0]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: usize, h: usize, bgrx: [u8; 4]) -> Image {
        Image::new(w, h, w * 4, PixelFormat::BGRX, bgrx.repeat(w * h)).unwrap()
    }

    #[test]
    fn frame_size_caps_the_long_edge_like_macos() {
        assert_eq!(frame_size(3840.0, 2160.0, 1.0, MAX_EDGE), (1280, 720));
        assert_eq!(frame_size(1440.0, 900.0, 2.0, MAX_EDGE), (1280, 800));
        assert_eq!(frame_size(800.0, 600.0, 1.0, MAX_EDGE), (800, 600), "never upscaled");
        assert_eq!(frame_size(616.0, 2000.0, 1.0, MAX_EDGE), (394, 1280));
        assert_eq!(frame_size(0.2, 0.2, 1.0, MAX_EDGE), (1, 1));
    }

    #[test]
    fn pixel_formats_from_visual_masks() {
        let f = PixelFormat::from_masks(32, 0xff0000, 0xff00, 0xff, false).unwrap();
        assert!(f.is_bgrx());
        assert_eq!(f.rgb(&[1, 2, 3, 9], 0), [3, 2, 1]);
        let be = PixelFormat::from_masks(32, 0xff0000, 0xff00, 0xff, true).unwrap();
        assert_eq!(be.rgb(&[9, 3, 2, 1], 0), [3, 2, 1]);
        let rgbx = PixelFormat::from_masks(32, 0xff, 0xff00, 0xff0000, false).unwrap();
        assert_eq!(rgbx.rgb(&[3, 2, 1, 0], 0), [3, 2, 1]);
        let packed = PixelFormat::from_masks(24, 0xff0000, 0xff00, 0xff, false).unwrap();
        assert_eq!(packed.rgb(&[0, 0, 0, 1, 2, 3], 1), [3, 2, 1]);
        assert!(PixelFormat::from_masks(16, 0xf800, 0x7e0, 0x1f, false).is_err());
        assert!(PixelFormat::from_masks(32, 0x3ff00000, 0xffc00, 0x3ff, false).is_err(), "30-bit");
        assert_eq!(stride(5, 24, 32), 16);
        assert_eq!(stride(5, 32, 32), 20);
    }

    #[test]
    fn mask_keeps_only_the_rects() {
        let mut img = solid(10, 4, [255, 255, 255, 0]);
        img.mask_outside(&[[2, 1, 3, 2], [4, 1, 3, 1], [-5, 3, 6, 9]]);
        let lit: Vec<String> = (0..4)
            .map(|y| (0..10).map(|x| if img.data[y * 40 + x * 4] == 255 { '#' } else { '.' }).collect())
            .collect();
        assert_eq!(lit, ["..........", "..#####...", "..###.....", "#........."]);
        let mut none = solid(3, 2, [7, 7, 7, 7]);
        none.mask_outside(&[]);
        assert!(none.data.iter().all(|&b| b == 0), "no rect keeps nothing");
    }

    #[test]
    fn clear_rects_and_masks_black_out_spans() {
        let mut img = solid(6, 2, [9, 9, 9, 0]);
        img.clear_rects(&[[1, 0, 2, 1], [5, 1, 9, 9], [-3, -3, 1, 1]]);
        let lit = |img: &Image| -> Vec<String> {
            (0..img.height).map(|y| (0..img.width).map(|x| if img.data[y * img.stride + x * 4] != 0 { '#' } else { '.' }).collect()).collect()
        };
        assert_eq!(lit(&img), ["#..###", "#####."]);
        let mut img = solid(6, 2, [9, 9, 9, 0]);
        img.apply_mask(&[1, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 1]);
        assert_eq!(lit(&img), ["#..##.", ".....#"]);
    }

    #[test]
    fn downscale_averages_boxes_and_converts_to_rgb() {
        // 4x2 image: left half pure blue (BGRX), right half pure red.
        let mut data = Vec::new();
        for _ in 0..2 {
            data.extend([255, 0, 0, 0, 255, 0, 0, 0, 0, 0, 255, 0, 0, 0, 255, 0]);
        }
        let img = Image::new(4, 2, 16, PixelFormat::BGRX, data).unwrap();
        let mut out = Vec::new();
        assert_eq!(img.to_rgb(2, 1, &mut out), (2, 1));
        assert_eq!(out, [0, 0, 255, 255, 0, 0]);
        assert_eq!(img.to_rgb(1, 1, &mut out), (1, 1));
        assert_eq!(out, [128, 0, 128]);
        assert_eq!(img.to_rgb(8, 8, &mut out), (4, 2), "never upscales");
        assert_eq!(&out[..6], [0, 0, 255, 0, 0, 255]);
        // Padded rows of a packed 24-bit image.
        let f = PixelFormat::from_masks(24, 0xff0000, 0xff00, 0xff, false).unwrap();
        let img = Image::new(1, 2, 4, f, vec![10, 20, 30, 0, 30, 40, 50, 0]).unwrap();
        img.to_rgb(1, 1, &mut out);
        assert_eq!(out, [40, 30, 20]);
    }

    #[test]
    fn blit_clips_and_converts() {
        let mut canvas = Image::black(4, 3);
        let f = PixelFormat::from_masks(32, 0xff, 0xff00, 0xff0000, false).unwrap(); // RGBX
        let src = Image::new(3, 3, 12, f, [9, 8, 7, 0].repeat(9)).unwrap();
        canvas.blit(&src, 2, 1, [0, 0, 3, 3]);
        let lit: Vec<(usize, usize)> =
            (0..3).flat_map(|y| (0..4).map(move |x| (x, y))).filter(|&(x, y)| canvas.data[y * 16 + x * 4] != 0).collect();
        assert_eq!(lit, [(2, 1), (2, 2)]);
        assert_eq!(&canvas.data[16 + 8..16 + 12], [7, 8, 9, 0]);
        let mut c2 = Image::black(2, 2);
        c2.blit(&solid(5, 5, [1, 2, 3, 0]), -1, -1, [0, 0, 2, 2]);
        assert!(c2.data.chunks(4).all(|p| p == [1, 2, 3, 0]));
    }

    #[test]
    fn rects_round_outward_to_pixels() {
        assert_eq!(rect_to_pixels([100.0, 100.0, 400.0, 300.0], [92.0, 92.0, 616.0, 316.0], 1.0), [8, 8, 400, 300]);
        assert_eq!(rect_to_pixels([10.5, 0.0, 1.0, 1.0], [0.0, 0.0, 100.0, 100.0], 2.0), [21, 0, 2, 2]);
        assert_eq!(rect_to_pixels([10.2, 0.0, 1.0, 1.0], [0.0, 0.0, 100.0, 100.0], 1.0), [10, 0, 2, 1]);
    }

    #[test]
    fn encodes_a_jpeg() {
        let jpeg = encode_jpeg(&[200u8; 16 * 8 * 3], 16, 8, JPEG_QUALITY).unwrap();
        assert_eq!(&jpeg[..2], [0xff, 0xd8]);
    }

    #[test]
    fn luma_grid_matches_frame_gate() {
        use freefall_client_core::frame_gate::FrameGate;
        let rgb = [100u8, 150, 200].repeat(32 * 16);
        let bgra = [200u8, 150, 100, 0].repeat(32 * 16);
        assert_eq!(luma_grid_rgb(&rgb, 32, 16), FrameGate::grid_bgra(&bgra, 32, 16, 32 * 4));
    }
}
