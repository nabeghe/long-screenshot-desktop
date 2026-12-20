use std::sync::Arc;

use realfft::RealFftPlanner;
use rustfft::num_complex::Complex;

/// Least blank space between a cut side panel and the scrolling content, in px.
pub const SIDE_PADDING: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbFrame {
    pub width: usize,
    pub height: usize,
    /// Contiguous row-major RGB24 bytes: `(y * width + x) * 3`.
    pub data: Vec<u8>,
}

impl RgbFrame {
    pub fn new(width: usize, height: usize, data: Vec<u8>) -> Self {
        assert_eq!(data.len(), width * height * 3, "RGB buffer size mismatch");
        Self {
            width,
            height,
            data,
        }
    }

    pub fn filled(width: usize, height: usize, color: [u8; 3]) -> Self {
        let mut data = Vec::with_capacity(width * height * 3);
        for _ in 0..(width * height) {
            data.extend_from_slice(&color);
        }
        Self {
            width,
            height,
            data,
        }
    }

    #[inline]
    pub fn row(&self, y: usize) -> &[u8] {
        let start = y * self.width * 3;
        &self.data[start..start + self.width * 3]
    }

    #[inline]
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
        let idx = (y * self.width + x) * 3;
        [self.data[idx], self.data[idx + 1], self.data[idx + 2]]
    }

    pub fn slice_rows(&self, start_y: usize, end_y: usize) -> Self {
        let s = start_y * self.width * 3;
        let e = end_y * self.width * 3;
        Self {
            width: self.width,
            height: end_y - start_y,
            data: self.data[s..e].to_vec(),
        }
    }

    pub fn crop_columns(&self, left: usize, right: usize) -> Self {
        let out_w = right - left;
        let mut out = Vec::with_capacity(self.height * out_w * 3);
        for y in 0..self.height {
            let row = self.row(y);
            out.extend_from_slice(&row[left * 3..right * 3]);
        }
        Self {
            width: out_w,
            height: self.height,
            data: out,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShiftStatus {
    Matched,
    Static,
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShiftResult {
    pub status: ShiftStatus,
    pub dy: isize,
    pub score: f64,
    pub static_top: usize,
    pub static_bottom: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StitchEvent {
    Merged,
    Pending,
    Moved,
    Idle,
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProcessOutcome {
    pub event: StitchEvent,
    pub height_added: usize,
    pub score: f64,
    pub static_top: usize,
    pub static_bottom: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResampleMode {
    Box,
    Nearest,
}

#[inline]
fn channel_gap(a: &[u8], b: &[u8], idx: usize) -> u8 {
    let dr = a[idx].abs_diff(b[idx]);
    let dg = a[idx + 1].abs_diff(b[idx + 1]);
    let db = a[idx + 2].abs_diff(b[idx + 2]);
    dr.max(dg).max(db)
}

/// Fast strided check to skip idle frames without touching every pixel.
pub fn frames_differ(a: &RgbFrame, b: &RgbFrame) -> bool {
    frames_differ_with(a, b, 8, 0.0005)
}

pub fn frames_differ_with(
    a: &RgbFrame,
    b: &RgbFrame,
    pixel_threshold: u8,
    min_changed_ratio: f64,
) -> bool {
    if a.width != b.width || a.height != b.height {
        return true;
    }
    let mut changed = 0usize;
    let mut total = 0usize;
    let mut y = 0usize;
    while y < a.height {
        let ra = a.row(y);
        let rb = b.row(y);
        let mut x = 0usize;
        while x < a.width {
            let idx = x * 3;
            if channel_gap(ra, rb, idx) > pixel_threshold {
                changed += 1;
            }
            total += 1;
            x += 4;
        }
        y += 4;
    }
    if total == 0 {
        return false;
    }
    (changed as f64 / total as f64) >= min_changed_ratio
}

/// Find unchanged sticky header and footer heights between two frames of the same size.
pub fn detect_static_bounds(prev: &RgbFrame, curr: &RgbFrame, row_threshold: f64) -> (usize, usize) {
    let h = prev.height;
    let w = prev.width;
    if h == 0 || w == 0 {
        return (0, 0);
    }
    // Ignore outer 5% columns when wide enough so scrollbars and window shadows don't break header/footer detection
    let margin = if w >= 100 { (w as f64 * 0.05) as usize } else { 0 };
    let inner_w = w.saturating_sub(2 * margin);
    if inner_w == 0 {
        return (0, 0);
    }
    let sx = (inner_w / 250).max(1);
    let col_end = w - margin;
    let sampled_cols = (margin..col_end).step_by(sx).count();
    let denom = (sampled_cols * 3) as f64;

    let mut row_diff = vec![0.0_f64; h];
    for (y, diff_out) in row_diff.iter_mut().enumerate() {
        let rp = prev.row(y);
        let rc = curr.row(y);
        let mut sum = 0u64;
        let mut x = margin;
        while x < col_end {
            let idx = x * 3;
            sum += rp[idx].abs_diff(rc[idx]) as u64
                + rp[idx + 1].abs_diff(rc[idx + 1]) as u64
                + rp[idx + 2].abs_diff(rc[idx + 2]) as u64;
            x += sx;
        }
        *diff_out = sum as f64 / denom;
    }

    let max_static = h / 3;
    let top_static = row_diff[..max_static]
        .iter()
        .position(|&v| v >= row_threshold)
        .unwrap_or(max_static);

    let bottom_static = row_diff[h - max_static..]
        .iter()
        .rev()
        .position(|&v| v >= row_threshold)
        .unwrap_or(max_static);

    let min_dynamic = 64.max(h / 3);
    if h.saturating_sub(top_static + bottom_static) < min_dynamic {
        return (0, 0);
    }
    (top_static, bottom_static)
}

/// Normalized cross-correlation of two stacks of vertical gradients at every vertical shift, by FFT.
fn shift_scores(d_a: &[f64], d_b: &[f64], m: usize, cols: usize) -> (f64, Vec<f64>, Vec<f64>) {
    let n_fft = (2 * m - 1).next_power_of_two();
    let mut planner = RealFftPlanner::<f64>::new();
    let r2c = planner.plan_fft_forward(n_fft);
    let c2r = planner.plan_fft_inverse(n_fft);

    let spec_len = n_fft / 2 + 1;
    let mut prod = vec![Complex::new(0.0, 0.0); spec_len];
    let mut in_a = vec![0.0_f64; n_fft];
    let mut in_b = vec![0.0_f64; n_fft];
    let mut fa = r2c.make_output_vec();
    let mut fb = r2c.make_output_vec();
    let mut scratch = r2c.make_scratch_vec();

    for c in 0..cols {
        in_a[..m].iter_mut().enumerate().for_each(|(y, dst)| {
            *dst = d_a[y * cols + c];
        });
        in_a[m..].fill(0.0);
        in_b[..m].iter_mut().enumerate().for_each(|(y, dst)| {
            *dst = d_b[y * cols + c];
        });
        in_b[m..].fill(0.0);

        r2c.process_with_scratch(&mut in_a, &mut fa, &mut scratch)
            .expect("r2c forward failed");
        r2c.process_with_scratch(&mut in_b, &mut fb, &mut scratch)
            .expect("r2c forward failed");

        for k in 0..spec_len {
            prod[k] += fa[k] * fb[k].conj();
        }
    }

    // realfft inverse requires real DC and Nyquist bins
    prod[0].im = 0.0;
    prod[spec_len - 1].im = 0.0;

    let mut corr = vec![0.0_f64; n_fft];
    let mut inv_scratch = c2r.make_scratch_vec();
    c2r.process_with_scratch(&mut prod, &mut corr, &mut inv_scratch)
        .expect("c2r inverse failed");
    let inv_scale = 1.0 / n_fft as f64;
    for v in &mut corr {
        *v *= inv_scale;
    }

    let mut cs_a = vec![0.0_f64; m + 1];
    let mut cs_b = vec![0.0_f64; m + 1];
    for y in 0..m {
        let mut ea = 0.0_f64;
        let mut eb = 0.0_f64;
        let row = y * cols;
        for c in 0..cols {
            let va = d_a[row + c];
            let vb = d_b[row + c];
            ea += va * va;
            eb += vb * vb;
        }
        cs_a[y + 1] = cs_a[y] + ea;
        cs_b[y + 1] = cs_b[y] + eb;
    }

    let min_energy = 10.0 * cols as f64;
    let norm = |val: f64, energy: f64| -> f64 {
        if energy > min_energy {
            val / energy
        } else {
            0.0
        }
    };

    let zero = norm(corr[0], (cs_a[m] * cs_b[m]).sqrt());
    let mut down = Vec::with_capacity(m.saturating_sub(1));
    let mut up = Vec::with_capacity(m.saturating_sub(1));
    for s in 1..m {
        down.push(norm(corr[s], ((cs_a[m] - cs_a[s]) * cs_b[m - s]).sqrt()));
        up.push(norm(
            corr[n_fft - s],
            (cs_a[m - s] * (cs_b[m] - cs_b[s])).sqrt(),
        ));
    }
    (zero, down, up)
}

fn best_shifts(down: &[f64], up: &[f64], lo: usize, hi: usize, count: usize) -> Vec<(f64, isize)> {
    let mut found = Vec::new();
    for (scores, sign) in [(down, 1_isize), (up, -1_isize)] {
        if lo == 0 || hi < lo || lo > scores.len() {
            continue;
        }
        let end = hi.min(scores.len());
        let mut window = scores[lo - 1..end].to_vec();
        for _ in 0..count {
            if window.is_empty() {
                break;
            }
            let (mut best_k, mut best_v) = (0usize, f64::NEG_INFINITY);
            for (k, &v) in window.iter().enumerate() {
                if v > best_v {
                    best_v = v;
                    best_k = k;
                }
            }
            if best_v <= 0.0 {
                break;
            }
            found.push((best_v, sign * (lo + best_k) as isize));
            let clear_lo = best_k.saturating_sub(3);
            let clear_hi = (best_k + 4).min(window.len());
            window[clear_lo..clear_hi].fill(0.0);
        }
    }
    // Stable sort by descending score so equal scores keep smaller |dy| first
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found
}

/// Estimate the vertical scroll offset `dy` between two same-sized RGB frames.
/// Positive `dy` means the page was scrolled down (`curr[y] == prev[y + dy]`), negative means up.
pub fn estimate_shift(prev: &RgbFrame, curr: &RgbFrame, tolerance: f64) -> ShiftResult {
    assert_eq!(
        (prev.width, prev.height),
        (curr.width, curr.height),
        "Frame shape mismatch"
    );

    if !frames_differ(prev, curr) {
        return ShiftResult {
            status: ShiftStatus::Static,
            dy: 0,
            score: 1.0,
            static_top: 0,
            static_bottom: 0,
        };
    }

    let h = prev.height;
    let w = prev.width;
    let (static_top, static_bottom) = detect_static_bounds(prev, curr, 6.0);

    let margin = if w >= 100 { (w as f64 * 0.05) as usize } else { 0 };
    let inner_w = w.saturating_sub(2 * margin);
    let sx = (inner_w / 160).max(1);
    let mut xs: Vec<usize> = (margin..w - margin).step_by(sx).collect();
    if xs.is_empty() {
        return ShiftResult {
            status: ShiftStatus::Lost,
            dy: 0,
            score: 0.0,
            static_top: 0,
            static_bottom: 0,
        };
    }

    let band_top = static_top;
    let band_bottom = h - static_bottom;
    let n = band_bottom - band_top;
    if n < 2 {
        return ShiftResult {
            status: ShiftStatus::Lost,
            dy: 0,
            score: 0.0,
            static_top: 0,
            static_bottom: 0,
        };
    }

    // Exclude unchanged columns (static sidebars and uniform margins) when enough active columns remain
    let sample_rows: Vec<usize> = (band_top..band_bottom).step_by(4).collect();
    let active_cols: Vec<usize> = xs
        .iter()
        .copied()
        .filter(|&x| {
            let mut sum = 0u64;
            for &y in &sample_rows {
                let rp = prev.row(y);
                let rc = curr.row(y);
                let idx = x * 3;
                sum += rp[idx].abs_diff(rc[idx]) as u64
                    + rp[idx + 1].abs_diff(rc[idx + 1]) as u64
                    + rp[idx + 2].abs_diff(rc[idx + 2]) as u64;
            }
            let mean = sum as f64 / (sample_rows.len() * 3) as f64;
            mean > 1.5
        })
        .collect();

    if active_cols.len() >= 8.max((xs.len() as f64 * 0.15) as usize) {
        xs = active_cols;
    }
    let cols = xs.len();

    // Extract sampled sub-frames a_s, b_s (n x cols x 3) and grayscales ga, gb
    let mut a_sub = vec![0u8; n * cols * 3];
    let mut b_sub = vec![0u8; n * cols * 3];
    let mut ga = vec![0.0_f64; n * cols];
    let mut gb = vec![0.0_f64; n * cols];
    let mut static_rows = vec![false; n];

    for (rel_y, static_slot) in static_rows.iter_mut().enumerate().take(n) {
        let y = band_top + rel_y;
        let rp = prev.row(y);
        let rc = curr.row(y);
        let mut gap_sum = 0u64;
        for (c, &x) in xs.iter().enumerate() {
            let src_idx = x * 3;
            let dst_idx = (rel_y * cols + c) * 3;
            let (pr, pg, pb) = (rp[src_idx], rp[src_idx + 1], rp[src_idx + 2]);
            let (cr, cg, cb) = (rc[src_idx], rc[src_idx + 1], rc[src_idx + 2]);
            a_sub[dst_idx] = pr;
            a_sub[dst_idx + 1] = pg;
            a_sub[dst_idx + 2] = pb;
            b_sub[dst_idx] = cr;
            b_sub[dst_idx + 1] = cg;
            b_sub[dst_idx + 2] = cb;

            let g = pr.abs_diff(cr).max(pg.abs_diff(cg)).max(pb.abs_diff(cb));
            gap_sum += g as u64;

            let pos = rel_y * cols + c;
            ga[pos] = 0.299 * pr as f64 + 0.587 * pg as f64 + 0.114 * pb as f64;
            gb[pos] = 0.299 * cr as f64 + 0.587 * cg as f64 + 0.114 * cb as f64;
        }
        *static_slot = (gap_sum as f64 / cols as f64) < 2.0;
    }

    let follow_limit = tolerance * 0.5;
    let num_bands = cols.min(4);
    let mut band_starts = Vec::with_capacity(num_bands + 1);
    for i in 0..num_bands {
        band_starts.push((i * cols) / num_bands);
    }
    band_starts.push(cols);

    let compute_textured = |gray: &[f64]| -> Vec<bool> {
        let mut out = vec![false; n * num_bands];
        for y in 0..n {
            let row = &gray[y * cols..(y + 1) * cols];
            for b in 0..num_bands {
                let mut mn = f64::INFINITY;
                let mut mx = f64::NEG_INFINITY;
                for &v in &row[band_starts[b]..band_starts[b + 1]] {
                    if v < mn {
                        mn = v;
                    }
                    if v > mx {
                        mx = v;
                    }
                }
                out[y * num_bands + b] = (mx - mn) > 12.0;
            }
        }
        out
    };
    let textured_a = compute_textured(&ga);
    let textured_b = compute_textured(&gb);

    let overlap_range = |dy: isize| -> (usize, usize) {
        if dy >= 0 {
            let d = dy as usize;
            (d, 0)
        } else {
            let d = (-dy) as usize;
            (0, d)
        }
    };

    let agreement = |dy: isize, score: f64, ignore_static: bool| -> (f64, usize) {
        let (p0, c0) = overlap_range(dy);
        let overlap_len = n - dy.unsigned_abs();
        let mut informative_count = 0usize;
        let mut agreeing_count = 0usize;
        let mut total_error = 0.0_f64;
        let mut total_cells = 0usize;

        for k in 0..overlap_len {
            let py = p0 + k;
            let cy = c0 + k;
            let row_masked = ignore_static && static_rows[cy];
            for b in 0..num_bands {
                let bs = band_starts[b];
                let be = band_starts[b + 1];
                let b_len = be - bs;
                let mut gap_sum = 0u64;
                for c in bs..be {
                    let ai = (py * cols + c) * 3;
                    let bi = (cy * cols + c) * 3;
                    let g = a_sub[ai]
                        .abs_diff(b_sub[bi])
                        .max(a_sub[ai + 1].abs_diff(b_sub[bi + 1]))
                        .max(a_sub[ai + 2].abs_diff(b_sub[bi + 2]));
                    gap_sum += g as u64;
                }
                let err = gap_sum as f64 / b_len as f64;
                total_error += err;
                total_cells += 1;

                let is_textured =
                    textured_a[py * num_bands + b] || textured_b[cy * num_bands + b];
                if is_textured && !row_masked {
                    informative_count += 1;
                    if err < follow_limit {
                        agreeing_count += 1;
                    }
                }
            }
        }

        if informative_count < 16 {
            let err_mean = if total_cells > 0 {
                total_error / total_cells as f64
            } else {
                f64::INFINITY
            };
            if err_mean < 3.0 && (dy == 0 || score >= 0.85) {
                (1.0, 0)
            } else {
                (0.0, 0)
            }
        } else {
            (
                agreeing_count as f64 / informative_count as f64,
                agreeing_count,
            )
        }
    };

    let stuck_bars = |dy: isize| -> (usize, usize) {
        let (p0, c0) = overlap_range(dy);
        let overlap_len = n - dy.unsigned_abs();
        let mut top_proven: Option<usize> = None;
        let mut bottom_proven: Option<usize> = None;

        for k in 0..overlap_len {
            let py = p0 + k;
            let cy = c0 + k;
            let mut gap_sum = 0u64;
            for c in 0..cols {
                let ai = (py * cols + c) * 3;
                let bi = (cy * cols + c) * 3;
                let g = a_sub[ai]
                    .abs_diff(b_sub[bi])
                    .max(a_sub[ai + 1].abs_diff(b_sub[bi + 1]))
                    .max(a_sub[ai + 2].abs_diff(b_sub[bi + 2]));
                gap_sum += g as u64;
            }
            let follows = (gap_sum as f64 / cols as f64) < follow_limit;
            let (upper_y, lower_y) = if dy > 0 { (cy, py) } else { (py, cy) };
            if follows && !static_rows[upper_y] && top_proven.is_none() {
                top_proven = Some(k);
            }
            if follows && !static_rows[lower_y] {
                bottom_proven = Some(overlap_len - 1 - k);
            }
        }

        match (top_proven, bottom_proven) {
            (Some(t), Some(b)) => (t, b),
            _ => (0, 0),
        }
    };

    let m = n - 1;
    let mut d_a = vec![0.0_f64; m * cols];
    let mut d_b = vec![0.0_f64; m * cols];
    for y in 0..m {
        for c in 0..cols {
            d_a[y * cols + c] = ga[(y + 1) * cols + c] - ga[y * cols + c];
            d_b[y * cols + c] = gb[(y + 1) * cols + c] - gb[y * cols + c];
        }
    }

    let usual_overlap = (m / 2).min(30.max((n as f64 * 0.15) as usize));
    let least_overlap = (m / 2).min(24.max((n as f64 * 0.06) as usize));
    if m <= usual_overlap {
        return ShiftResult {
            status: ShiftStatus::Lost,
            dy: 0,
            score: 0.0,
            static_top: 0,
            static_bottom: 0,
        };
    }

    let search = |da: &[f64], db: &[f64], ignore_static: bool| -> Option<ShiftResult> {
        let (zero, down, up) = shift_scores(da, db, m, cols);
        let passes = [
            (1, m - usual_overlap, 0.5_f64),
            (m - usual_overlap + 1, m - least_overlap, 0.8_f64),
        ];

        for &(lo, hi, needed) in &passes {
            if lo > hi {
                continue;
            }
            let mut proposals: Vec<(f64, isize)> = best_shifts(&down, &up, lo, hi, 3)
                .into_iter()
                .filter(|&(score, _)| score >= 0.2)
                .collect();
            if lo == 1 {
                proposals.push((zero, 0));
            }
            proposals.sort_by(|a, b| b.0.total_cmp(&a.0));

            let mut ranked: Vec<(f64, usize, f64, isize)> = Vec::new();
            for (score, dy) in proposals {
                let (share, agreeing) = agreement(dy, score, ignore_static);
                ranked.push((share, agreeing, score, dy));
                if share >= 0.98 {
                    break;
                }
            }
            if ranked.is_empty() {
                continue;
            }
            ranked.sort_by(|a, b| {
                b.0.total_cmp(&a.0)
                    .then_with(|| b.2.total_cmp(&a.2))
                    .then_with(|| a.3.abs().cmp(&b.3.abs()))
            });

            let (share, agreeing, score, dy) = ranked[0];
            let runner_up = if ranked.len() > 1 { ranked[1].0 } else { 0.0 };
            let stands_out =
                lo == 1 && agreeing >= 64 && share >= 0.1 && share >= 3.0 * runner_up;

            if share >= needed || stands_out {
                if dy == 0 {
                    return Some(ShiftResult {
                        status: ShiftStatus::Static,
                        dy: 0,
                        score,
                        static_top,
                        static_bottom,
                    });
                } else {
                    let (bt, bb) = stuck_bars(dy);
                    return Some(ShiftResult {
                        status: ShiftStatus::Matched,
                        dy,
                        score,
                        static_top: static_top + bt,
                        static_bottom: static_bottom + bb,
                    });
                }
            }
        }
        None
    };

    if let Some(found) = search(&d_a, &d_b, false) {
        return found;
    }

    let any_static = static_rows.iter().any(|&v| v);
    let all_static = static_rows.iter().all(|&v| v);
    if any_static && !all_static {
        let mut da_masked = d_a;
        let mut db_masked = d_b;
        for y in 0..m {
            if static_rows[y] && static_rows[y + 1] {
                for c in 0..cols {
                    da_masked[y * cols + c] = 0.0;
                    db_masked[y * cols + c] = 0.0;
                }
            }
        }
        if let Some(found) = search(&da_masked, &db_masked, true) {
            return found;
        }
    }

    ShiftResult {
        status: ShiftStatus::Lost,
        dy: 0,
        score: 0.0,
        static_top: 0,
        static_bottom: 0,
    }
}

/// Immutable view of the stitched strips for lock-free preview rendering.
#[derive(Clone)]
pub struct StitchSnapshot {
    pub strips: Vec<Arc<RgbFrame>>,
    pub left: usize,
    pub padding: (usize, usize),
    pub fill: [u8; 3],
    pub width: usize,
    pub height: usize,
    pub viewport_top: usize,
    pub viewport_height: usize,
    pub lost: bool,
}

impl StitchSnapshot {
    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// Render `src_box = (x0, y0, x1, y1)` to `out_size = (out_w, out_h)` in O(out_w * out_h) time.
    pub fn render_region(
        &self,
        src_box: (usize, usize, usize, usize),
        out_size: (usize, usize),
        resample: ResampleMode,
    ) -> RgbFrame {
        let (out_w, out_h) = out_size;
        if out_w == 0 || out_h == 0 {
            return RgbFrame::filled(out_w.max(1), out_h.max(1), self.fill);
        }
        if self.padding == (0, 0) {
            return self.render_strips(src_box, out_size, resample);
        }
        let (x0, y0, x1, y1) = src_box;
        let box_w = (x1 - x0).max(1) as f64;
        let inner_total_w = self.width.saturating_sub(self.padding.0 + self.padding.1);
        let inner_x0 = x0.saturating_sub(self.padding.0);
        let inner_x1 = x1.saturating_sub(self.padding.0).min(inner_total_w);
        let scale = out_w as f64 / box_w;

        let mut out = RgbFrame::filled(out_w, out_h, self.fill);
        if inner_x1 > inner_x0 {
            let inner_w = (((inner_x1 - inner_x0) as f64) * scale).round().max(1.0) as usize;
            let inner = self.render_strips((inner_x0, y0, inner_x1, y1), (inner_w, out_h), resample);
            let dst_x = (((inner_x0 + self.padding.0) as isize - x0 as isize) as f64 * scale)
                .round() as isize;
            for y in 0..out_h {
                for ix in 0..inner.width {
                    let ox = dst_x + ix as isize;
                    if ox >= 0 && (ox as usize) < out_w {
                        let p = inner.pixel(ix, y);
                        let idx = (y * out_w + ox as usize) * 3;
                        out.data[idx] = p[0];
                        out.data[idx + 1] = p[1];
                        out.data[idx + 2] = p[2];
                    }
                }
            }
        }
        out
    }

    fn render_strips(
        &self,
        src_box: (usize, usize, usize, usize),
        out_size: (usize, usize),
        resample: ResampleMode,
    ) -> RgbFrame {
        let (x0, y0, x1, y1) = src_box;
        let x0 = x0 + self.left;
        let x1 = x1 + self.left;
        let (out_w, out_h) = out_size;
        let src_w = (x1.saturating_sub(x0)).max(1);
        let src_h = (y1.saturating_sub(y0)).max(1);

        let mut offsets = Vec::with_capacity(self.strips.len() + 1);
        offsets.push(0usize);
        for strip in &self.strips {
            offsets.push(offsets.last().unwrap() + strip.height);
        }

        let mut out = vec![0u8; out_w * out_h * 3];

        // When downscaling heavily or using Box, sample directly from strips in O(out_w * out_h)
        if resample == ResampleMode::Box && src_h > out_h {
            let supersample_y = (src_h / out_h).clamp(1, 3);
            let supersample_x = (src_w / out_w).clamp(1, 3);
            for oy in 0..out_h {
                let fy0 = y0 + (oy * src_h) / out_h;
                let fy1 = (y0 + ((oy + 1) * src_h) / out_h).max(fy0 + 1).min(y1);
                let y_step = ((fy1 - fy0) / supersample_y).max(1);
                for ox in 0..out_w {
                    let fx0 = x0 + (ox * src_w) / out_w;
                    let fx1 = (x0 + ((ox + 1) * src_w) / out_w).max(fx0 + 1).min(x1);
                    let x_step = ((fx1 - fx0) / supersample_x).max(1);

                    let (mut sr, mut sg, mut sb, mut cnt) = (0u64, 0u64, 0u64, 0u64);
                    let mut sy = fy0;
                    while sy < fy1 {
                        let si = offsets.partition_point(|&off| off <= sy).saturating_sub(1);
                        let strip = &self.strips[si];
                        let local_y = sy - offsets[si];
                        let row = strip.row(local_y);
                        let mut sx = fx0;
                        while sx < fx1 {
                            let idx = sx * 3;
                            sr += row[idx] as u64;
                            sg += row[idx + 1] as u64;
                            sb += row[idx + 2] as u64;
                            cnt += 1;
                            sx += x_step;
                        }
                        sy += y_step;
                    }
                    let dst = (oy * out_w + ox) * 3;
                    #[allow(clippy::manual_checked_ops)]
                    if cnt > 0 {
                        out[dst] = (sr / cnt) as u8;
                        out[dst + 1] = (sg / cnt) as u8;
                        out[dst + 2] = (sb / cnt) as u8;
                    }
                }
            }
            return RgbFrame::new(out_w, out_h, out);
        }

        // Nearest or near 1:1 / upscaled
        for oy in 0..out_h {
            let sy = (y0 + (oy * src_h) / out_h).min(y1.saturating_sub(1));
            let si = offsets.partition_point(|&off| off <= sy).saturating_sub(1);
            let strip = &self.strips[si];
            let local_y = (sy - offsets[si]).min(strip.height.saturating_sub(1));
            let row = strip.row(local_y);
            for ox in 0..out_w {
                let sx = (x0 + (ox * src_w) / out_w).min(x1.saturating_sub(1));
                let src_idx = sx * 3;
                let dst_idx = (oy * out_w + ox) * 3;
                out[dst_idx] = row[src_idx];
                out[dst_idx + 1] = row[src_idx + 1];
                out[dst_idx + 2] = row[src_idx + 2];
            }
        }
        RgbFrame::new(out_w, out_h, out)
    }
}

#[derive(Clone)]
struct Checkpoint {
    strips: Vec<Arc<RgbFrame>>,
    top: isize,
    bottom: isize,
    top_static: usize,
    bottom_static: usize,
    bars: (usize, usize),
    ref_frame: Arc<RgbFrame>,
    ref_y: isize,
    merge_count: usize,
}

/// Vertical stitcher for continuous screen capture that follows the screen in both directions.
pub struct StreamingStitcher {
    strips: Vec<Arc<RgbFrame>>,
    frame_height: usize,
    frame_width: usize,
    scroll_votes: Vec<i32>,
    static_votes: Vec<i32>,
    scrolling_columns: (usize, usize),
    side_padding: (usize, usize),
    side_fill: [u8; 3],
    moves_noted: usize,
    pub keep_static_sides: bool,
    top: isize,
    bottom: isize,
    top_static: usize,
    bottom_static: usize,
    bars: (usize, usize),
    ref_frame: Arc<RgbFrame>,
    ref_y: isize,
    view_y: isize,
    last_seen_frame: Arc<RgbFrame>,
    pending: Option<(Arc<RgbFrame>, ShiftResult)>,
    still_frames: usize,
    max_checkpoints: usize,
    checkpoints: Vec<Checkpoint>,
    burst_checkpointed: bool,
    height_since_checkpoint: usize,
    pub merge_count: usize,
    pub lost: bool,
}

impl StreamingStitcher {
    pub fn new(initial_frame: RgbFrame) -> Self {
        Self::with_max_checkpoints(initial_frame, 20)
    }

    pub fn with_max_checkpoints(initial_frame: RgbFrame, max_checkpoints: usize) -> Self {
        let fh = initial_frame.height;
        let fw = initial_frame.width;
        let frame = Arc::new(initial_frame);
        Self {
            strips: vec![Arc::clone(&frame)],
            frame_height: fh,
            frame_width: fw,
            scroll_votes: vec![0; fw],
            static_votes: vec![0; fw],
            scrolling_columns: (0, fw),
            side_padding: (0, 0),
            side_fill: [0, 0, 0],
            moves_noted: 0,
            keep_static_sides: false,
            top: 0,
            bottom: fh as isize,
            top_static: 0,
            bottom_static: 0,
            bars: (0, 0),
            ref_frame: Arc::clone(&frame),
            ref_y: 0,
            view_y: 0,
            last_seen_frame: frame,
            pending: None,
            still_frames: 0,
            max_checkpoints,
            checkpoints: Vec::new(),
            burst_checkpointed: false,
            height_since_checkpoint: 0,
            merge_count: 0,
            lost: false,
        }
    }

    fn columns(&self) -> (usize, usize) {
        if self.keep_static_sides {
            (0, self.frame_width)
        } else {
            self.scrolling_columns
        }
    }

    fn padding(&self) -> (usize, usize) {
        if self.keep_static_sides {
            (0, 0)
        } else {
            self.side_padding
        }
    }

    pub fn width(&self) -> usize {
        let (left, right) = self.columns();
        let (pl, pr) = self.padding();
        right - left + pl + pr
    }

    pub fn height(&self) -> usize {
        (self.bottom - self.top) as usize
    }

    pub fn viewport_top(&self) -> usize {
        (self.view_y - self.top).max(0) as usize
    }

    pub fn can_undo(&self) -> bool {
        !self.checkpoints.is_empty()
    }

    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    fn save_checkpoint(&mut self) {
        if self.max_checkpoints == 0 {
            return;
        }
        self.checkpoints.push(Checkpoint {
            strips: self.strips.clone(),
            top: self.top,
            bottom: self.bottom,
            top_static: self.top_static,
            bottom_static: self.bottom_static,
            bars: self.bars,
            ref_frame: Arc::clone(&self.ref_frame),
            ref_y: self.ref_y,
            merge_count: self.merge_count,
        });
        if self.checkpoints.len() > self.max_checkpoints {
            self.checkpoints.remove(0);
        }
        self.burst_checkpointed = true;
        self.height_since_checkpoint = 0;
    }

    fn paint(&mut self, rows: Arc<RgbFrame>, y: isize) {
        let end = y + rows.height as isize;
        let mut above = Vec::new();
        let mut below = Vec::new();
        let mut offset = self.top;

        for strip in &self.strips {
            let strip_end = offset + strip.height as isize;
            if offset < y {
                if strip_end <= y {
                    above.push(Arc::clone(strip));
                } else {
                    above.push(Arc::new(strip.slice_rows(0, (y - offset) as usize)));
                }
            }
            if strip_end > end {
                if offset >= end {
                    below.push(Arc::clone(strip));
                } else {
                    below.push(Arc::new(
                        strip.slice_rows((end - offset) as usize, strip.height),
                    ));
                }
            }
            offset = strip_end;
        }

        above.push(rows);
        above.extend(below);
        self.strips = above;
        self.top = self.top.min(y);
        self.bottom = self.bottom.max(end);
    }

    fn note_columns(&mut self, prev: &RgbFrame, curr: &RgbFrame, result: ShiftResult) {
        let dy = result.dy;
        let top = result.static_top;
        let bottom = self.frame_height - result.static_bottom;
        let abs_dy = dy.unsigned_abs();
        if bottom <= top + abs_dy {
            return;
        }
        let (row_start, row_end) = if dy > 0 {
            (top, bottom - abs_dy)
        } else {
            (top + abs_dy, bottom)
        };

        let sample_rows: Vec<usize> = (row_start..row_end).step_by(4).collect();
        let mut page_rows: Vec<usize> = Vec::new();
        for &ry in &sample_rows {
            let sy = (ry as isize + dy) as usize;
            let rc = curr.row(ry);
            let rp = prev.row(sy);
            let mut gt4 = 0usize;
            for x in 0..self.frame_width {
                if channel_gap(rc, rp, x * 3) > 4 {
                    gt4 += 1;
                }
            }
            if (gt4 as f64 / self.frame_width as f64) < 0.5 {
                page_rows.push(ry);
            }
        }
        if page_rows.len() < 16 {
            return;
        }

        self.moves_noted += 1;
        let pr_len = page_rows.len() as f64;
        for x in 0..self.frame_width {
            let mut in_place_gt12 = 0usize;
            let mut along_gt12 = 0usize;
            let idx = x * 3;
            for &ry in &page_rows {
                let sy = (ry as isize + dy) as usize;
                let rc = curr.row(ry);
                let rp_same = prev.row(ry);
                let rp_shift = prev.row(sy);
                if channel_gap(rc, rp_same, idx) > 12 {
                    in_place_gt12 += 1;
                }
                if channel_gap(rc, rp_shift, idx) > 12 {
                    along_gt12 += 1;
                }
            }
            let in_place = in_place_gt12 as f64 / pr_len;
            let along_scroll = along_gt12 as f64 / pr_len;
            if in_place >= 0.01 && along_scroll < in_place * 0.25 {
                self.scroll_votes[x] += 1;
            }
            if along_scroll >= 0.01 && in_place < along_scroll * 0.25 {
                self.static_votes[x] += 1;
            }
        }

        let scrolling: Vec<usize> = (0..self.frame_width)
            .filter(|&x| self.scroll_votes[x] > self.static_votes[x])
            .collect();
        if scrolling.is_empty() {
            return;
        }

        let min_static_votes = 2.max(self.moves_noted / 2) as i32;
        let is_static: Vec<bool> = (0..self.frame_width)
            .map(|x| self.static_votes[x] >= min_static_votes && self.scroll_votes[x] == 0)
            .collect();
        let is_blank: Vec<bool> = (0..self.frame_width)
            .map(|x| self.scroll_votes[x] == 0 && !is_static[x])
            .collect();

        let s_first = scrolling[0];
        let s_last = *scrolling.last().unwrap();
        let band_rows: Vec<usize> = (top..bottom).step_by(4).collect();
        if band_rows.is_empty() {
            return;
        }

        let mut background: Vec<[u8; 3]> = Vec::with_capacity(band_rows.len());
        let scroll_xs: Vec<usize> = (s_first..=s_last).step_by(4).collect();
        let mut ch_buf = Vec::with_capacity(scroll_xs.len());
        for &ry in &band_rows {
            let rc = curr.row(ry);
            let mut med = [0u8; 3];
            for ch in 0..3 {
                ch_buf.clear();
                for &x in &scroll_xs {
                    ch_buf.push(rc[x * 3 + ch]);
                }
                ch_buf.sort_unstable();
                med[ch] = ch_buf[ch_buf.len() / 2];
            }
            background.push(med);
        }

        let mut col_gaps = Vec::with_capacity(band_rows.len());
        let like_page: Vec<bool> = (0..self.frame_width)
            .map(|x| {
                col_gaps.clear();
                for (i, &ry) in band_rows.iter().enumerate() {
                    let rc = curr.row(ry);
                    let bg = background[i];
                    let idx = x * 3;
                    let g = rc[idx]
                        .abs_diff(bg[0])
                        .max(rc[idx + 1].abs_diff(bg[1]))
                        .max(rc[idx + 2].abs_diff(bg[2]));
                    col_gaps.push(g);
                }
                col_gaps.sort_unstable();
                col_gaps[col_gaps.len() / 2] < 2
            })
            .collect();

        let mut left = 0usize;
        let mut right = self.frame_width;
        if is_static[..s_first].iter().any(|&v| v) {
            left = s_first;
            while left > 0 && is_blank[left - 1] && like_page[left - 1] {
                left -= 1;
            }
        }
        if is_static[s_last + 1..].iter().any(|&v| v) {
            right = s_last + 1;
            while right < self.frame_width && is_blank[right] && like_page[right] {
                right += 1;
            }
        }

        self.scrolling_columns = (left, right);
        self.side_padding = (
            if left > 0 {
                SIDE_PADDING.saturating_sub(s_first - left)
            } else {
                0
            },
            if right < self.frame_width {
                SIDE_PADDING.saturating_sub(right - s_last - 1)
            } else {
                0
            },
        );

        let mut fill = [0u8; 3];
        let mut bg_ch = Vec::with_capacity(background.len());
        for ch in 0..3 {
            bg_ch.clear();
            for bg in &background {
                bg_ch.push(bg[ch]);
            }
            bg_ch.sort_unstable();
            fill[ch] = bg_ch[bg_ch.len() / 2];
        }
        self.side_fill = fill;
    }

    fn commit(&mut self, frame: Arc<RgbFrame>, result: ShiftResult) -> usize {
        let y = self.ref_y + result.dy;
        let below = y + self.frame_height as isize - self.bottom;
        let above = self.top - y;
        let added = below.max(above).max(0) as usize;

        if added > 0
            && (!self.burst_checkpointed || self.height_since_checkpoint >= self.frame_height)
        {
            self.save_checkpoint();
        }
        if result.dy != 0 {
            self.bars = (result.static_top, result.static_bottom);
            let prev_ref = Arc::clone(&self.ref_frame);
            self.note_columns(&prev_ref, &frame, result);
        }

        let (top_bar, bottom_bar) = self.bars;
        let first = if above > 0 {
            self.top_static = top_bar;
            0
        } else {
            (top_bar as isize).max(self.top + self.top_static as isize - y) as usize
        };
        let last = if below > 0 {
            self.bottom_static = bottom_bar;
            self.frame_height
        } else {
            ((self.frame_height - bottom_bar) as isize)
                .min(self.bottom - self.bottom_static as isize - y) as usize
        };

        if last > first {
            let slice = if first == 0 && last == frame.height {
                Arc::clone(&frame)
            } else {
                Arc::new(frame.slice_rows(first, last))
            };
            self.paint(slice, y + first as isize);
        }

        self.ref_frame = frame;
        self.ref_y = y;
        self.pending = None;
        if added > 0 {
            self.merge_count += 1;
            self.height_since_checkpoint += added;
        }
        added
    }

    pub fn flush_pending(&mut self) -> usize {
        if let Some((frame, result)) = self.pending.take() {
            self.commit(frame, result)
        } else {
            0
        }
    }

    pub fn process_frame(&mut self, frame: RgbFrame) -> ProcessOutcome {
        self.process_frame_with(frame, 20.0, 2)
    }

    pub fn process_frame_with(
        &mut self,
        frame: RgbFrame,
        tolerance: f64,
        settle_frames: usize,
    ) -> ProcessOutcome {
        if !frames_differ(&self.last_seen_frame, &frame) {
            self.still_frames += 1;
            let mut added = 0usize;
            let mut pending_res = None;
            if self.pending.is_some() && self.still_frames >= settle_frames {
                pending_res = self.pending.as_ref().map(|p| p.1);
                added = self.flush_pending();
            }
            if self.still_frames >= (settle_frames + 8).max(10) {
                self.burst_checkpointed = false;
            }
            if added > 0 {
                let r = pending_res.unwrap();
                return ProcessOutcome {
                    event: StitchEvent::Merged,
                    height_added: added,
                    score: r.score,
                    static_top: r.static_top,
                    static_bottom: r.static_bottom,
                };
            }
            return ProcessOutcome {
                event: StitchEvent::Idle,
                height_added: 0,
                score: 0.0,
                static_top: 0,
                static_bottom: 0,
            };
        }

        let frame = Arc::new(frame);
        self.last_seen_frame = Arc::clone(&frame);
        self.still_frames = 0;

        let mut result = estimate_shift(&self.ref_frame, &frame, tolerance);
        let mut added = 0usize;
        if let Some((_, held_res)) = &self.pending {
            let held = held_res.dy;
            let turned_back = if held > 0 {
                result.dy < held
            } else {
                result.dy > held
            };
            if result.status == ShiftStatus::Lost || turned_back {
                added = self.flush_pending();
                result = estimate_shift(&self.ref_frame, &frame, tolerance);
            }
        }

        if result.status == ShiftStatus::Lost {
            self.lost = true;
            return ProcessOutcome {
                event: StitchEvent::Lost,
                height_added: added,
                score: result.score,
                static_top: result.static_top,
                static_bottom: result.static_bottom,
            };
        }

        self.lost = false;
        self.pending = None;
        self.view_y = self.ref_y + result.dy;

        if result.status == ShiftStatus::Static {
            if frames_differ(&self.ref_frame, &frame) {
                self.commit(frame, result);
            }
            return ProcessOutcome {
                event: if added > 0 {
                    StitchEvent::Merged
                } else {
                    StitchEvent::Idle
                },
                height_added: added,
                score: result.score,
                static_top: result.static_top,
                static_bottom: result.static_bottom,
            };
        }

        let dynamic_height = self.frame_height - result.static_top - result.static_bottom;
        let small_threshold = 25.max(220.min((dynamic_height as f64 * 0.20) as usize)) as isize;
        if result.dy.abs() < small_threshold {
            self.pending = Some((frame, result));
            return ProcessOutcome {
                event: if added > 0 {
                    StitchEvent::Merged
                } else {
                    StitchEvent::Pending
                },
                height_added: added,
                score: result.score,
                static_top: result.static_top,
                static_bottom: result.static_bottom,
            };
        }

        added += self.commit(frame, result);
        ProcessOutcome {
            event: if added > 0 {
                StitchEvent::Merged
            } else {
                StitchEvent::Moved
            },
            height_added: added,
            score: result.score,
            static_top: result.static_top,
            static_bottom: result.static_bottom,
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(cp) = self.checkpoints.pop() else {
            return false;
        };
        self.strips = cp.strips;
        self.top = cp.top;
        self.bottom = cp.bottom;
        self.top_static = cp.top_static;
        self.bottom_static = cp.bottom_static;
        self.bars = cp.bars;
        self.ref_frame = cp.ref_frame;
        self.ref_y = cp.ref_y;
        self.merge_count = cp.merge_count;

        self.view_y = self.ref_y;
        self.lost = false;
        self.pending = None;
        self.still_frames = 0;
        self.burst_checkpointed = false;
        self.height_since_checkpoint = 0;
        true
    }

    pub fn snapshot(&self) -> StitchSnapshot {
        StitchSnapshot {
            strips: self.strips.clone(),
            left: self.columns().0,
            padding: self.padding(),
            fill: self.side_fill,
            width: self.width(),
            height: self.height(),
            viewport_top: self.viewport_top(),
            viewport_height: self.frame_height,
            lost: self.lost,
        }
    }

    pub fn to_image(&self) -> RgbFrame {
        let (left, right) = self.columns();
        let (pad_l, pad_r) = self.padding();
        let inner_w = right - left;
        let out_w = inner_w + pad_l + pad_r;
        let out_h = self.height();
        let mut data = Vec::with_capacity(out_w * out_h * 3);

        for strip in &self.strips {
            for y in 0..strip.height {
                for _ in 0..pad_l {
                    data.extend_from_slice(&self.side_fill);
                }
                let row = strip.row(y);
                data.extend_from_slice(&row[left * 3..right * 3]);
                for _ in 0..pad_r {
                    data.extend_from_slice(&self.side_fill);
                }
            }
        }
        RgbFrame::new(out_w, out_h, data)
    }
}
