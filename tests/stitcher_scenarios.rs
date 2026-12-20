use longscreenshot::stitcher::{RgbFrame, StitchEvent, StreamingStitcher, SIDE_PADDING};

const W: usize = 480;
const VH: usize = 420;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn range(&mut self, lo: usize, hi: usize) -> usize {
        lo + (self.next() as usize) % (hi - lo)
    }
}

fn fill_rect(frame: &mut RgbFrame, x0: usize, y0: usize, x1: usize, y1: usize, color: [u8; 3]) {
    for y in y0.min(frame.height)..y1.min(frame.height) {
        for x in x0.min(frame.width)..x1.min(frame.width) {
            let idx = (y * frame.width + x) * 3;
            frame.data[idx] = color[0];
            frame.data[idx + 1] = color[1];
            frame.data[idx + 2] = color[2];
        }
    }
}

fn text_page(height: usize, seed: u64, width: usize, x0: usize) -> RgbFrame {
    let mut rng = Rng(seed);
    let mut page = RgbFrame::filled(width, height, [246, 246, 246]);
    let mut y = 8usize;
    while y + 11 < height {
        let mut x = x0;
        for _ in 0..rng.range(4, 12) {
            let ww = rng.range(12, 46);
            if x + ww + 12 >= width {
                break;
            }
            let c = rng.range(20, 130) as u8;
            fill_rect(&mut page, x, y, x + ww, y + 11, [c, c, c]);
            x += ww + rng.range(6, 12);
        }
        y += 20;
    }
    page
}

fn glide(stops: &[usize], step: usize) -> Vec<usize> {
    let mut out = vec![stops[0]];
    for &target in &stops[1..] {
        let mut cur = *out.last().unwrap() as isize;
        let tgt = target as isize;
        while cur != tgt {
            let d = tgt - cur;
            let s = step as isize;
            cur += d.clamp(-s, s);
            out.push(cur as usize);
        }
    }
    out
}

fn run_stitch(frames: Vec<RgbFrame>) -> StreamingStitcher {
    let mut s = StreamingStitcher::new(frames[0].clone());
    for f in frames.into_iter().skip(1) {
        s.process_frame(f);
    }
    s.flush_pending();
    s
}

#[test]
fn small_step_smooth_scroll_and_reverse_upward_scroll() {
    let page = text_page(1400, 1, W, 16);
    let offsets = glide(&[0, 600, 200, 860], 12);
    let frames: Vec<RgbFrame> = offsets
        .iter()
        .map(|&y| page.slice_rows(y, y + VH))
        .collect();
    let s = run_stitch(frames);
    assert_eq!(s.to_image(), page.slice_rows(0, 860 + VH));
}

#[test]
fn page_down_large_jump_still_stitches_cleanly() {
    let page = text_page(1500, 2, W, 16);
    let step = (VH as f64 * 0.85) as usize; // leaves 15% overlap
    let mut frames = Vec::new();
    let mut y = 0usize;
    while y + VH <= page.height {
        frames.push(page.slice_rows(y, y + VH));
        y += step;
    }
    frames.push(page.slice_rows(page.height - VH, page.height));
    let s = run_stitch(frames);
    assert_eq!(s.to_image(), page);
}

#[test]
fn lost_when_scrolled_past_full_screen_then_recovers() {
    let page = text_page(1600, 3, W, 16);
    let mut s = StreamingStitcher::new(page.slice_rows(0, VH));
    // Jump completely past the first screen
    let lost = s.process_frame(page.slice_rows(600, 600 + VH));
    assert_eq!(lost.event, StitchEvent::Lost);
    assert!(s.lost);

    // Scroll back into overlap
    let recovered = s.process_frame(page.slice_rows(200, 200 + VH));
    assert_eq!(recovered.event, StitchEvent::Merged);
    assert!(!s.lost);
}

#[test]
fn busy_page_with_animated_box_still_matches() {
    let page = text_page(1200, 4, W, 16);
    let offsets = glide(&[0, 500], 60);
    let mut frames = Vec::new();
    for (i, &y) in offsets.iter().enumerate() {
        let mut f = page.slice_rows(y, y + VH);
        // Animated widget at fixed screen corner changing color every frame
        let color = [((i * 53) % 255) as u8, ((i * 97) % 255) as u8, 180];
        fill_rect(&mut f, W - 90, 50, W - 15, 130, color);
        frames.push(f);
    }
    let s = run_stitch(frames);
    assert!(!s.lost);
    assert_eq!(s.height(), 500 + VH);
}

#[test]
fn static_side_panel_is_cropped_and_toggleable() {
    let page = text_page(1200, 5, W, 130);
    let offsets = glide(&[0, 600], 60);
    let mut frames = Vec::new();
    for &y in &offsets {
        let mut f = page.slice_rows(y, y + VH);
        // Draw static left sidebar (cols 0..100)
        fill_rect(&mut f, 0, 0, 100, VH, [30, 34, 40]);
        for row in (20..VH - 20).step_by(30) {
            fill_rect(&mut f, 14, row, 82, row + 10, [180, 185, 195]);
        }
        frames.push(f);
    }
    let mut s = run_stitch(frames);
    assert!(s.width() < W, "Expected static sidebar to be cropped, got width {}", s.width());

    s.keep_static_sides = true;
    assert_eq!(s.width(), W);
    assert_eq!(s.to_image().width, W);
}

#[test]
fn side_panel_cut_right_at_content_gets_padding() {
    let page = text_page(1000, 24, W, 100);
    let offsets = glide(&[0, 480], 60);
    let mut frames = Vec::new();
    for &y in &offsets {
        let mut f = page.slice_rows(y, y + VH);
        // Sidebar flush against x=100
        fill_rect(&mut f, 0, 0, 100, VH, [28, 32, 38]);
        for row in (16..VH - 16).step_by(28) {
            fill_rect(&mut f, 12, row, 88, row + 9, [200, 200, 210]);
        }
        frames.push(f);
    }
    let s = run_stitch(frames);
    let snap = s.snapshot();
    assert!(snap.left >= 95);
    assert!(snap.padding.0 <= SIDE_PADDING);
}
