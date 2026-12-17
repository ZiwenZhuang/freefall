//! Cheap change detection for screen frames: a dense 256 x 160 luma sample
//! grid per frame; a frame counts as changed when any point moves by more than
//! `threshold`. Returns the changed region in frame pixels. Pure, unit tested.
//! Mirrors `app/Sources/FreefallClient/FrameGate.swift`.

pub const COLS: usize = 256;
pub const ROWS: usize = 160;
pub const DEFAULT_THRESHOLD: u8 = 6;

#[derive(Debug, Clone)]
pub struct FrameGate {
    pub threshold: u8,
    last: Option<Vec<u8>>,
}

impl Default for FrameGate {
    fn default() -> Self {
        Self::new(DEFAULT_THRESHOLD)
    }
}

impl FrameGate {
    pub fn new(threshold: u8) -> Self {
        FrameGate { threshold, last: None }
    }

    pub fn last(&self) -> Option<&[u8]> {
        self.last.as_deref()
    }

    /// Sample a 256 x 160 luma grid from 32-bit BGRA pixels (same formula as Swift:
    /// `(B * 29 + G * 150 + R * 77) >> 8`).
    pub fn grid_bgra(bytes: &[u8], width: usize, height: usize, bytes_per_row: usize) -> Vec<u8> {
        Self::sample(bytes, width, height, bytes_per_row, 2, 1, 0)
    }

    /// Sample a 256 x 160 luma grid from 32-bit RGBA pixels.
    pub fn grid_rgba(bytes: &[u8], width: usize, height: usize, bytes_per_row: usize) -> Vec<u8> {
        Self::sample(bytes, width, height, bytes_per_row, 0, 1, 2)
    }

    fn sample(
        bytes: &[u8],
        width: usize,
        height: usize,
        bytes_per_row: usize,
        r_off: usize,
        g_off: usize,
        b_off: usize,
    ) -> Vec<u8> {
        let mut out = vec![0u8; COLS * ROWS];
        if width == 0 || height == 0 || bytes.is_empty() {
            return out;
        }
        let xs: Vec<usize> = (0..COLS)
            .map(|c| (width - 1).min((c * width + width / 2) / COLS) * 4)
            .collect();
        for r in 0..ROWS {
            let row_idx = (height - 1).min((r * height + height / 2) / ROWS);
            let row_start = row_idx * bytes_per_row;
            if row_start >= bytes.len() {
                continue;
            }
            for (c, &x_off) in xs.iter().enumerate() {
                let o = row_start + x_off;
                if o + 2 < bytes.len() {
                    let b = bytes[o + b_off] as u32;
                    let g = bytes[o + g_off] as u32;
                    let rv = bytes[o + r_off] as u32;
                    out[r * COLS + c] = ((b * 29 + g * 150 + rv * 77) >> 8) as u8;
                }
            }
        }
        out
    }

    /// Feed a luma grid; returns `None` when unchanged, else `[x, y, w, h]` in frame pixels.
    /// The first frame reports the full `[0, 0, width, height]`. The baseline updates
    /// only when a change is reported so gradual small updates accumulate.
    pub fn feed(&mut self, grid: &[u8], width: u32, height: u32) -> Option<[i64; 4]> {
        let Some(prev) = &self.last else {
            self.last = Some(grid.to_vec());
            return Some([0, 0, width as i64, height as i64]);
        };
        if prev.len() != grid.len() {
            self.last = Some(grid.to_vec());
            return Some([0, 0, width as i64, height as i64]);
        }
        let mut min_c = usize::MAX;
        let mut min_r = usize::MAX;
        let mut max_c: isize = -1;
        let mut max_r: isize = -1;
        let thr = self.threshold as i32;
        for (i, (&a, &b)) in grid.iter().zip(prev.iter()).enumerate() {
            if (a as i32 - b as i32).abs() > thr {
                let r = i / COLS;
                let c = i % COLS;
                min_c = min_c.min(c);
                max_c = max_c.max(c as isize);
                min_r = min_r.min(r);
                max_r = max_r.max(r as isize);
            }
        }
        if max_c < 0 {
            return None;
        }
        self.last = Some(grid.to_vec());
        let cw = width as f64 / COLS as f64;
        let rh = height as f64 / ROWS as f64;
        let x = (min_c as f64 * cw) as i64;
        let y = (min_r as f64 * rh) as i64;
        let w = ((max_c + 1) as f64 * cw) as i64 - x;
        let h = ((max_r + 1) as f64 * rh) as i64 - y;
        Some([x, y, w, h])
    }

    pub fn reset(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_bgra(w: usize, h: usize, v: u8) -> Vec<u8> {
        vec![v; w * h * 4]
    }

    #[test]
    fn first_frame_is_full_rect_and_identical_frame_is_unchanged() {
        let mut g = FrameGate::default();
        let buf = solid_bgra(1280, 800, 100);
        let grid = FrameGate::grid_bgra(&buf, 1280, 800, 1280 * 4);
        assert_eq!(g.feed(&grid, 1280, 800), Some([0, 0, 1280, 800]));
        assert_eq!(g.feed(&grid, 1280, 800), None);
    }

    #[test]
    fn detects_small_typed_region_and_gradual_drift() {
        let mut g = FrameGate::default();
        let mut buf = solid_bgra(1280, 800, 100);
        let g0 = FrameGate::grid_bgra(&buf, 1280, 800, 1280 * 4);
        assert!(g.feed(&g0, 1280, 800).is_some());

        // Paint a 20x10 patch around (640, 400) with luma +20
        for y in 400..410 {
            for x in 640..660 {
                let o = (y * 1280 + x) * 4;
                buf[o..o + 3].fill(120);
            }
        }
        let g1 = FrameGate::grid_bgra(&buf, 1280, 800, 1280 * 4);
        let rect = g.feed(&g1, 1280, 800).expect("change detected");
        assert!(rect[0] <= 640 && rect[0] + rect[2] >= 655, "{rect:?}");
        assert!(rect[1] <= 400 && rect[1] + rect[3] >= 405, "{rect:?}");

        // Gradual drift: +4 then +4 (each <= 6, total +8 > 6) must fire on the second step
        let mut g_drift = FrameGate::default();
        let base = vec![100u8; COLS * ROWS];
        assert!(g_drift.feed(&base, 1280, 800).is_some());
        let mut step1 = base.clone();
        step1[0] = 104;
        assert_eq!(g_drift.feed(&step1, 1280, 800), None);
        let mut step2 = base;
        step2[0] = 108;
        assert!(g_drift.feed(&step2, 1280, 800).is_some());
    }
}
