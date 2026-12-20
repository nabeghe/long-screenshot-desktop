use std::fs;

use longscreenshot::recording::{replay, FrameRecorder};
use longscreenshot::stitcher::{RgbFrame, StreamingStitcher};

struct SplitMix64(u64);
impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn range(&mut self, lo: usize, hi: usize) -> usize {
        lo + (self.next_u64() as usize) % (hi - lo)
    }
}

fn text_page(height: usize, width: usize, seed: u64) -> RgbFrame {
    let mut rng = SplitMix64(seed);
    let mut page = RgbFrame::filled(width, height, [246, 246, 246]);
    let mut y = 8usize;
    while y + 11 < height {
        let mut x = 16usize;
        let words = rng.range(4, 12);
        for _ in 0..words {
            let ww = rng.range(12, 48);
            if x + ww + 8 >= width {
                break;
            }
            let c = rng.range(20, 130) as u8;
            for py in y..y + 11 {
                for px in x..x + ww {
                    let idx = (py * width + px) * 3;
                    page.data[idx] = c;
                    page.data[idx + 1] = c;
                    page.data[idx + 2] = c;
                }
            }
            x += ww + rng.range(6, 14);
        }
        y += 20;
    }
    page
}

#[test]
fn recorded_session_replays_to_exact_same_stitch() {
    let page = text_page(1400, 480, 30);
    let vh = 420usize;
    let mut frames = Vec::new();
    for off in (0..=600).step_by(30) {
        frames.push(page.slice_rows(off, off + vh));
    }
    for off in (450..600).rev().step_by(30) {
        frames.push(page.slice_rows(off, off + vh));
    }

    let tmp = std::env::temp_dir().join(format!("scrollstitch_rec_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);

    let mut session = Vec::new();
    for f in &frames {
        for _ in 0..3 {
            session.push(f.clone());
        }
    }

    let mut recorder = FrameRecorder::new(&tmp).unwrap();
    for f in &session {
        recorder.add(f);
    }
    recorder.close().unwrap();

    let mut live = StreamingStitcher::new(session[0].clone());
    let mut events = Vec::new();
    for f in &session[1..] {
        events.push(live.process_frame(f.clone()).event);
    }
    live.flush_pending();

    let (replayed, replayed_events) = replay(&tmp, 20.0).unwrap();
    assert_eq!(replayed_events, events);
    assert_eq!(replayed.to_image(), live.to_image());

    let png_count = fs::read_dir(&tmp)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("png"))
        .count();
    assert_eq!(png_count, frames.len());

    let _ = fs::remove_dir_all(&tmp);
}
