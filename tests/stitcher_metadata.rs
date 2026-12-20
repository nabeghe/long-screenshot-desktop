use longscreenshot::stitcher::{
    detect_static_bounds, estimate_shift, ResampleMode, RgbFrame, ShiftStatus, StitchEvent,
    StreamingStitcher,
};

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

fn make_page(height: usize, width: usize, seed: u64) -> RgbFrame {
    let mut rng = Rng(seed);
    let mut page = RgbFrame::filled(width, height, [246, 246, 246]);
    let mut y = 6usize;
    while y + 10 < height {
        let mut x = 16usize;
        for _ in 0..rng.range(4, 12) {
            let ww = rng.range(10, 44);
            if x + ww + 8 >= width {
                break;
            }
            let r = rng.range(20, 140) as u8;
            let g = rng.range(20, 140) as u8;
            let b = rng.range(20, 140) as u8;
            for py in y..y + 10 {
                for px in x..x + ww {
                    let idx = (py * width + px) * 3;
                    page.data[idx] = r;
                    page.data[idx + 1] = g;
                    page.data[idx + 2] = b;
                }
            }
            x += ww + rng.range(5, 12);
        }
        y += 18;
    }
    page
}

fn with_bars(slice: &RgbFrame, header_h: usize, footer_h: usize) -> RgbFrame {
    let mut out = slice.clone();
    for y in 0..header_h.min(out.height) {
        for x in 0..out.width {
            let idx = (y * out.width + x) * 3;
            out.data[idx] = 35;
            out.data[idx + 1] = 45;
            out.data[idx + 2] = 60;
        }
    }
    for y in out.height.saturating_sub(footer_h)..out.height {
        for x in 0..out.width {
            let idx = (y * out.width + x) * 3;
            out.data[idx] = 40;
            out.data[idx + 1] = 50;
            out.data[idx + 2] = 65;
        }
    }
    out
}

#[test]
fn smooth_continuous_scroll_matches_ground_truth_pixels() {
    let page = make_page(1400, 400, 7);
    let vh = 400usize;
    let mut stitcher = StreamingStitcher::new(page.slice_rows(0, vh));
    for off in (100..=1000).step_by(100) {
        let res = stitcher.process_frame(page.slice_rows(off, off + vh));
        assert_eq!(res.event, StitchEvent::Merged);
    }
    stitcher.flush_pending();
    assert_eq!(stitcher.to_image(), page);
}

#[test]
fn sticky_header_and_footer_appear_only_at_edges() {
    let page = make_page(1200, 400, 11);
    let vh = 400usize;
    let f0 = with_bars(&page.slice_rows(0, vh), 48, 36);
    let f1 = with_bars(&page.slice_rows(120, 120 + vh), 48, 36);

    let (top_b, bot_b) = detect_static_bounds(&f0, &f1, 6.0);
    assert_eq!(top_b, 48);
    assert_eq!(bot_b, 36);

    let shift = estimate_shift(&f0, &f1, 20.0);
    assert_eq!(shift.status, ShiftStatus::Matched);
    assert_eq!(shift.dy, 120);
}

#[test]
fn undo_restores_previous_checkpoint_and_dimensions() {
    let page = make_page(1200, 400, 13);
    let vh = 400usize;
    let mut stitcher = StreamingStitcher::new(page.slice_rows(0, vh));
    stitcher.process_frame(page.slice_rows(150, 150 + vh));
    assert_eq!(stitcher.height(), 550);
    assert!(stitcher.can_undo());

    assert!(stitcher.undo());
    assert_eq!(stitcher.height(), 400);
    assert!(!stitcher.can_undo());
}

#[test]
fn snapshot_render_region_handles_tall_overview_and_zoomed_crop() {
    let page = make_page(1200, 300, 71);
    let vh = 300usize;
    let mut stitcher = StreamingStitcher::new(page.slice_rows(0, vh));
    for off in (100..=900).step_by(100) {
        stitcher.process_frame(page.slice_rows(off, off + vh));
    }
    stitcher.flush_pending();
    let snap = stitcher.snapshot();
    assert_eq!(snap.size(), (300, 1200));

    let overview = snap.render_region((0, 0, 300, 1200), (60, 240), ResampleMode::Box);
    assert_eq!((overview.width, overview.height), (60, 240));

    let crop = snap.render_region((50, 400, 200, 700), (300, 600), ResampleMode::Nearest);
    assert_eq!((crop.width, crop.height), (300, 600));
}
